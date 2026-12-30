#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod about_dialog;
mod app;
mod app_icons;
mod branches_view;
mod changes_dialogs;
mod chrome;
mod commit_diff_drawer;
mod context_menu;
mod debug_bridge;
mod diff_blame;
mod diff_standalone;
mod diff_workbench;
mod global_search;
mod history_dialogs;
mod history_view;
mod icons;
mod inspector;
mod menu_popover;
mod operations_view;
mod repo_mgmt_dialog;
mod repo_workbench;
mod settings_view;
mod sidebar;
mod syntax_theme;
mod theme;
mod theme_studio;
mod ui_primitives;
mod workspace_view;
mod worktrees_view;

use app::GitNestApp;
use gitnest_core::{MIN_MAIN_WINDOW_HEIGHT, MIN_MAIN_WINDOW_WIDTH};
use gitnest_runtime::WorkspaceRuntime;
use gpui_kit::component::TitleBar;
use gpui_kit::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use tokio::sync::mpsc;

pub const TRAY_MENU_SHOW_LABEL: &str = "显示 GitNest";
pub const TRAY_MENU_QUIT_LABEL: &str = "退出 GitNest";
pub const DEV_SECOND_INSTANCE_LOG: &str = "[GitNest] 开发实例未启动：已有 GitNest 正在运行。请先从系统托盘退出 GitNest，再运行 pnpm dev。";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemShellEvent {
    RestoreAndFocusMainWindow,
    ForceQuitFromTray,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// 1:1 对齐旧版 `window-state.ts::clampWindowState`：
/// 选择交集面积最大的显示器工作区（无交集回退主显示器），并钳制尺寸不小于 `min(1060, workArea.w) x min(720, workArea.h)`
pub fn clamp_window_state(
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    displays: &[DisplayRect],
    primary: DisplayRect,
) -> (i32, i32, u32, u32) {
    let w_i = (width as i32).max(1);
    let h_i = (height as i32).max(1);
    let right = x.saturating_add(w_i);
    let bottom = y.saturating_add(h_i);

    let mut best = primary;
    let mut best_area: i64 = 0;
    for d in displays {
        let d_right = d.x.saturating_add(d.width);
        let d_bottom = d.y.saturating_add(d.height);
        let ow = (right.min(d_right) - x.max(d.x)).max(0) as i64;
        let oh = (bottom.min(d_bottom) - y.max(d.y)).max(0) as i64;
        let area = ow * oh;
        if area > best_area {
            best_area = area;
            best = *d;
        }
    }

    let area_w = best.width.max(320);
    let area_h = best.height.max(240);
    let min_w = (MIN_MAIN_WINDOW_WIDTH as i32).min(area_w);
    let min_h = (MIN_MAIN_WINDOW_HEIGHT as i32).min(area_h);
    let clamped_w = w_i.clamp(min_w, area_w);
    let clamped_h = h_i.clamp(min_h, area_h);
    let max_x = best.x + (area_w - clamped_w).max(0);
    let max_y = best.y + (area_h - clamped_h).max(0);
    let clamped_x = x.clamp(best.x, max_x);
    let clamped_y = y.clamp(best.y, max_y);
    (clamped_x, clamped_y, clamped_w as u32, clamped_h as u32)
}

fn sanitize_instance_suffix() -> Option<String> {
    std::env::var("GITNEST_INSTANCE_ID")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(|raw| {
            raw.chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect()
        })
}

fn encode_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub struct SystemShellBridge {
    pub main_title: String,
    main_hwnd: AtomicIsize,
    tray_hwnd: AtomicIsize,
    stopped: AtomicBool,
}

impl SystemShellBridge {
    pub fn new(main_title: String) -> Arc<Self> {
        Arc::new(Self {
            main_title,
            main_hwnd: AtomicIsize::new(0),
            tray_hwnd: AtomicIsize::new(0),
            stopped: AtomicBool::new(false),
        })
    }

    #[cfg(windows)]
    fn resolve_main_hwnd(&self) -> isize {
        let cached = self.main_hwnd.load(Ordering::SeqCst);
        if cached != 0 {
            return cached;
        }
        let found = find_current_process_window_by_title(&self.main_title);
        if found != 0 {
            self.main_hwnd.store(found, Ordering::SeqCst);
        }
        found
    }

    pub fn hide_main_window(&self) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
            let hwnd = self.resolve_main_hwnd();
            if hwnd != 0 {
                unsafe {
                    ShowWindow(hwnd as *mut core::ffi::c_void, SW_HIDE);
                }
            }
        }
    }

    pub fn restore_and_focus_main_window(&self) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                IsIconic, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
            };
            let hwnd = self.resolve_main_hwnd();
            if hwnd != 0 {
                let raw = hwnd as *mut core::ffi::c_void;
                unsafe {
                    ShowWindow(raw, SW_SHOW);
                    if IsIconic(raw) != 0 {
                        ShowWindow(raw, SW_RESTORE);
                    }
                    SetForegroundWindow(raw);
                }
            }
        }
    }

    pub fn shutdown(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        #[cfg(windows)]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
            let th = self.tray_hwnd.swap(0, Ordering::SeqCst);
            if th != 0 {
                unsafe {
                    PostMessageW(th as *mut core::ffi::c_void, WM_CLOSE, 0, 0);
                }
            }
        }
    }
}

impl Drop for SystemShellBridge {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(windows)]
fn find_current_process_window_by_title(expected_title: &str) -> isize {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, GetWindowThreadProcessId,
    };

    struct SearchCtx {
        pid: u32,
        expected: String,
        matched: isize,
        fallback: isize,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> i32 {
        let ctx = unsafe { &mut *(lparam as *mut SearchCtx) };
        let mut win_pid: u32 = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut win_pid);
        }
        if win_pid != ctx.pid {
            return 1;
        }
        let mut buf = [0u16; 256];
        let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if len > 0 {
            let title = String::from_utf16_lossy(&buf[..len as usize]);
            if title == ctx.expected {
                ctx.matched = hwnd as isize;
                return 0;
            }
            if !title.contains("GitNest Diff") && title != "GitNestTrayHost" && ctx.fallback == 0 {
                ctx.fallback = hwnd as isize;
            }
        }
        1
    }

    let mut ctx = SearchCtx {
        pid: unsafe { GetCurrentProcessId() },
        expected: expected_title.to_string(),
        matched: 0,
        fallback: 0,
    };
    unsafe {
        EnumWindows(Some(enum_proc), &mut ctx as *mut SearchCtx as LPARAM);
    }
    if ctx.matched != 0 {
        ctx.matched
    } else {
        ctx.fallback
    }
}

#[cfg(windows)]
struct SingleInstanceGuard {
    mutex_handle: windows_sys::Win32::Foundation::HANDLE,
    wake_event: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
impl SingleInstanceGuard {
    fn acquire() -> Option<Self> {
        use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
        use windows_sys::Win32::System::Threading::{
            CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, OpenEventW, SetEvent,
        };

        if std::env::var("GITNEST_DISABLE_SINGLE_INSTANCE")
            .is_ok_and(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"))
        {
            return Some(Self {
                mutex_handle: std::ptr::null_mut(),
                wake_event: std::ptr::null_mut(),
            });
        }

        let suffix = sanitize_instance_suffix();
        let (mutex_str, wake_str) = match suffix {
            Some(s) => (
                format!("Local\\GitNestDesktopSingleInstance_{s}"),
                format!("Local\\GitNestDesktopWakeEvent_{s}"),
            ),
            None => (
                "Local\\GitNestDesktopSingleInstance".to_string(),
                "Local\\GitNestDesktopWakeEvent".to_string(),
            ),
        };
        let mutex_w = encode_wide_null(&mutex_str);
        let wake_w = encode_wide_null(&wake_str);
        let mutex_handle = unsafe { CreateMutexW(std::ptr::null(), 0, mutex_w.as_ptr()) };
        if mutex_handle.is_null() {
            return Some(Self {
                mutex_handle,
                wake_event: std::ptr::null_mut(),
            });
        }
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe {
                let ev = OpenEventW(EVENT_MODIFY_STATE, 0, wake_w.as_ptr());
                if !ev.is_null() {
                    SetEvent(ev);
                    CloseHandle(ev);
                }
                CloseHandle(mutex_handle);
            }
            eprintln!("{DEV_SECOND_INSTANCE_LOG}");
            return None;
        }
        let wake_event = unsafe { CreateEventW(std::ptr::null(), 0, 0, wake_w.as_ptr()) };
        Some(Self {
            mutex_handle,
            wake_event,
        })
    }

    fn spawn_wake_listener(
        &self,
        bridge: Arc<SystemShellBridge>,
        tx: mpsc::UnboundedSender<SystemShellEvent>,
    ) {
        use windows_sys::Win32::System::Threading::WaitForSingleObject;
        if self.wake_event.is_null() {
            return;
        }
        let raw_ev = self.wake_event as isize;
        let _ = std::thread::Builder::new()
            .name("gitnest-single-instance-wake".into())
            .spawn(move || {
                while !bridge.stopped.load(Ordering::SeqCst) {
                    let rc = unsafe { WaitForSingleObject(raw_ev as *mut core::ffi::c_void, 250) };
                    if rc == 0 {
                        bridge.restore_and_focus_main_window();
                        let _ = tx.send(SystemShellEvent::RestoreAndFocusMainWindow);
                    }
                }
            });
    }
}

#[cfg(windows)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            if !self.wake_event.is_null() {
                windows_sys::Win32::Foundation::CloseHandle(self.wake_event);
            }
            if !self.mutex_handle.is_null() {
                windows_sys::Win32::Foundation::CloseHandle(self.mutex_handle);
            }
        }
    }
}

#[cfg(windows)]
fn spawn_system_tray_thread(
    bridge: Arc<SystemShellBridge>,
    tx: mpsc::UnboundedSender<SystemShellEvent>,
) {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
        DispatchMessageW, GWLP_USERDATA, GetCursorPos, GetMessageW, GetWindowLongPtrW,
        IDI_APPLICATION, LoadIconW, MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage,
        RegisterClassW, SetForegroundWindow, SetWindowLongPtrW, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
        TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP, WM_CLOSE,
        WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP,
        WNDCLASSW,
    };

    if std::env::var("GITNEST_DISABLE_TRAY")
        .is_ok_and(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"))
    {
        return;
    }

    const WM_TRAY_ICON: u32 = WM_APP + 42;
    /// NSIS 安装/卸载器发送的优雅退出信号（`WM_APP + 99 = 0x8063`）：先移除托盘图标再通知主循环安全退出
    const WM_GITNEST_QUIT: u32 = WM_APP + 99;
    struct TrayCtx {
        bridge: Arc<SystemShellBridge>,
        tx: mpsc::UnboundedSender<SystemShellEvent>,
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_TRAY_ICON {
            let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const TrayCtx;
            if let Some(ctx) = unsafe { ptr.as_ref() } {
                let ev = (lparam as u32) & 0xffff;
                if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                    ctx.bridge.restore_and_focus_main_window();
                    let _ = ctx.tx.send(SystemShellEvent::RestoreAndFocusMainWindow);
                } else if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                    unsafe {
                        let hmenu = CreatePopupMenu();
                        if !hmenu.is_null() {
                            let show_w = encode_wide_null(TRAY_MENU_SHOW_LABEL);
                            let quit_w = encode_wide_null(TRAY_MENU_QUIT_LABEL);
                            AppendMenuW(hmenu, MF_STRING, 1001, show_w.as_ptr());
                            AppendMenuW(hmenu, MF_SEPARATOR, 0, std::ptr::null());
                            AppendMenuW(hmenu, MF_STRING, 1002, quit_w.as_ptr());
                            let mut pt = POINT { x: 0, y: 0 };
                            GetCursorPos(&mut pt);
                            SetForegroundWindow(hwnd);
                            let cmd = TrackPopupMenu(
                                hmenu,
                                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_LEFTALIGN,
                                pt.x,
                                pt.y,
                                0,
                                hwnd,
                                std::ptr::null(),
                            );
                            PostMessageW(hwnd, WM_NULL, 0, 0);
                            DestroyMenu(hmenu);
                            if cmd == 1001 {
                                ctx.bridge.restore_and_focus_main_window();
                                let _ = ctx.tx.send(SystemShellEvent::RestoreAndFocusMainWindow);
                            } else if cmd == 1002 {
                                let _ = ctx.tx.send(SystemShellEvent::ForceQuitFromTray);
                            }
                        }
                    }
                }
            }
            return 0;
        }
        if msg == WM_GITNEST_QUIT {
            let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const TrayCtx;
            if let Some(ctx) = unsafe { ptr.as_ref() } {
                let _ = ctx.tx.send(SystemShellEvent::ForceQuitFromTray);
            }
            unsafe {
                DestroyWindow(hwnd);
            }
            return 0;
        }
        if msg == WM_CLOSE {
            unsafe {
                DestroyWindow(hwnd);
            }
            return 0;
        }
        if msg == WM_DESTROY {
            unsafe {
                PostQuitMessage(0);
            }
            return 0;
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    let _ = std::thread::Builder::new()
        .name("gitnest-tray-win32".into())
        .spawn(move || unsafe {
            let hinst = GetModuleHandleW(std::ptr::null());
            let cls_name = encode_wide_null("GitNestTrayHostClass");
            let win_name = encode_wide_null("GitNestTrayHost");
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(tray_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: cls_name.as_ptr(),
            };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                0,
                cls_name.as_ptr(),
                win_name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinst,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return;
            }
            bridge.tray_hwnd.store(hwnd as isize, Ordering::SeqCst);
            let boxed_ctx = Box::new(TrayCtx {
                bridge: Arc::clone(&bridge),
                tx,
            });
            let ctx_ptr = Box::into_raw(boxed_ctx);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, ctx_ptr as isize);

            let mut nid: NOTIFYICONDATAW = core::mem::zeroed();
            nid.cbSize = core::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = 1;
            nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            nid.uCallbackMessage = WM_TRAY_ICON;
            let tray_icon = app_icons::load_app_hicon(16);
            nid.hIcon = if !tray_icon.is_null() {
                tray_icon
            } else {
                LoadIconW(std::ptr::null_mut(), IDI_APPLICATION)
            };
            for (i, ch) in "GitNest"
                .encode_utf16()
                .take(nid.szTip.len() - 1)
                .enumerate()
            {
                nid.szTip[i] = ch;
            }
            Shell_NotifyIconW(NIM_ADD, &nid);

            let mut msg: MSG = core::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            Shell_NotifyIconW(NIM_DELETE, &nid);
            let _ = Box::from_raw(ctx_ptr);
        });
}

fn parse_env_window_bounds() -> Option<(i32, i32, u32, u32)> {
    let raw = std::env::var("GITNEST_WINDOW_BOUNDS").ok()?;
    let nums: Vec<i32> = raw
        .split(',')
        .filter_map(|p| p.trim().parse::<i32>().ok())
        .collect();
    if nums.len() != 4 {
        return None;
    }
    let w = (nums[2].max(MIN_MAIN_WINDOW_WIDTH as i32)) as u32;
    let h = (nums[3].max(MIN_MAIN_WINDOW_HEIGHT as i32)) as u32;
    Some((nums[0], nums[1], w, h))
}

fn main() {
    app_icons::set_app_user_model_id();
    #[cfg(windows)]
    let single_instance = match SingleInstanceGuard::acquire() {
        Some(guard) => guard,
        None => return,
    };

    let win_title = std::env::var("GITNEST_WINDOW_TITLE")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "GitNest".to_string());
    let shell_bridge = SystemShellBridge::new(win_title.clone());
    let (shell_tx, shell_rx) = mpsc::unbounded_channel::<SystemShellEvent>();
    #[cfg(windows)]
    {
        single_instance.spawn_wake_listener(Arc::clone(&shell_bridge), shell_tx.clone());
        spawn_system_tray_thread(Arc::clone(&shell_bridge), shell_tx);
    }
    let shell_rx_cell = Arc::new(std::sync::Mutex::new(Some(shell_rx)));

    let env_bounds = parse_env_window_bounds();
    let debug_boot = Arc::new(std::sync::Mutex::new(
        debug_bridge::maybe_start_debug_server(win_title.clone()),
    ));

    let runtime = WorkspaceRuntime::bootstrap().expect("无法启动 GitNest 核心运行时");
    let saved_window_state = runtime.storage().load_window_state();

    application().with_assets(assets::Assets).run(move |cx| {
        init(cx);
        gpui_kit::component::set_locale("zh-CN");

        let displays: Vec<DisplayRect> = cx
            .displays()
            .into_iter()
            .map(|d| {
                let b = d.bounds();
                DisplayRect {
                    x: f32::from(b.origin.x).round() as i32,
                    y: f32::from(b.origin.y).round() as i32,
                    width: f32::from(b.size.width).round().max(320.0) as i32,
                    height: f32::from(b.size.height).round().max(240.0) as i32,
                }
            })
            .collect();
        let primary = displays.first().copied().unwrap_or(DisplayRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        });

        let (window_bounds, min_w, min_h) = if let Some((x, y, w, h)) = env_bounds {
            let (cx_x, cx_y, cw, ch) = clamp_window_state(x, y, w, h, &displays, primary);
            let b = Bounds::new(
                point(px(cx_x as f32), px(cx_y as f32)),
                size(px(cw as f32), px(ch as f32)),
            );
            (
                WindowBounds::Windowed(b),
                MIN_MAIN_WINDOW_WIDTH.min(cw) as f32,
                MIN_MAIN_WINDOW_HEIGHT.min(ch) as f32,
            )
        } else if let Some(st) = &saved_window_state {
            let (cx_x, cx_y, cw, ch) = clamp_window_state(
                st.bounds.x,
                st.bounds.y,
                st.bounds.width,
                st.bounds.height,
                &displays,
                primary,
            );
            let b = Bounds::new(
                point(px(cx_x as f32), px(cx_y as f32)),
                size(px(cw as f32), px(ch as f32)),
            );
            let wb = if st.maximized {
                WindowBounds::Maximized(b)
            } else {
                WindowBounds::Windowed(b)
            };
            (
                wb,
                MIN_MAIN_WINDOW_WIDTH.min(cw) as f32,
                MIN_MAIN_WINDOW_HEIGHT.min(ch) as f32,
            )
        } else {
            let cw = 1440_u32
                .min(primary.width as u32)
                .max(MIN_MAIN_WINDOW_WIDTH.min(primary.width as u32));
            let ch = 900_u32
                .min(primary.height as u32)
                .max(MIN_MAIN_WINDOW_HEIGHT.min(primary.height as u32));
            (
                WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(cw as f32), px(ch as f32)),
                    cx,
                )),
                MIN_MAIN_WINDOW_WIDTH.min(cw) as f32,
                MIN_MAIN_WINDOW_HEIGHT.min(ch) as f32,
            )
        };

        let options = WindowOptions {
            window_bounds: Some(window_bounds),
            window_min_size: Some(size(px(min_w), px(min_h))),
            ..TitleBar::window_options()
        };

        let rt = runtime.clone();
        let title_for_win = win_title.clone();
        let dbg_cell = Arc::clone(&debug_boot);
        let bridge_for_app = Arc::clone(&shell_bridge);
        let rx_for_app = Arc::clone(&shell_rx_cell);
        open_window(options, cx, move |window, cx| {
            window.set_window_title(&title_for_win);
            app_icons::apply_app_icon_to_process_windows();
            let taken_dbg = dbg_cell.lock().ok().and_then(|mut g| g.take());
            let taken_rx = rx_for_app.lock().ok().and_then(|mut g| g.take());
            cx.new(|cx| {
                let mut app = GitNestApp::new(rt, window, cx);
                app.attach_system_shell_bridge(bridge_for_app, taken_rx, window, cx);
                if let Some((handle, cmd_rx)) = taken_dbg {
                    app.attach_debug_bridge(handle, cmd_rx, window, cx);
                }
                app
            })
        })
        .detach_and_log_err(cx);
    });
}

#[cfg(test)]
mod tests {
    use crate::{DisplayRect, clamp_window_state};

    #[test]
    fn clamps_window_bounds_to_best_display_and_enforces_1060x720_floor() {
        let primary = DisplayRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let secondary = DisplayRect {
            x: 1920,
            y: 0,
            width: 1440,
            height: 900,
        };
        let displays = [primary, secondary];

        // 低于 1060x720 的历史尺寸被提升至 1060x720，且越界坐标回拉到主屏内
        let (x1, y1, w1, h1) = clamp_window_state(-5000, -3000, 680, 520, &displays, primary);
        assert_eq!((x1, y1, w1, h1), (0, 0, 1060, 720));

        // 落在副屏交集面积更大时保留在副屏并钳制右/下边界
        let (x2, y2, w2, h2) = clamp_window_state(2500, 400, 1200, 800, &displays, primary);
        assert_eq!((x2, y2, w2, h2), (2160, 100, 1200, 800));
    }
}
