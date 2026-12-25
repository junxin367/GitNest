#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod chrome;
mod commit_diff_drawer;
mod debug_bridge;
mod dialogs;
mod diff_standalone;
mod diff_workbench;
mod global_search;
mod history_view;
mod icons;
mod menu_popover;
mod inspector;
mod repo_mgmt_dialog;
mod repo_workbench;
mod sidebar;
mod theme;
mod ui_primitives;
mod workspace_view;
mod worktree_branch_view;

use app::GitNestApp;
use gitnest_runtime::WorkspaceRuntime;
use gpui_kit::component::TitleBar;
use gpui_kit::*;

#[cfg(windows)]
struct SingleInstanceGuard {
    handle: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
impl SingleInstanceGuard {
    fn acquire() -> Option<Self> {
        use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
        use windows_sys::Win32::System::Threading::CreateMutexW;

        if std::env::var("GITNEST_DISABLE_SINGLE_INSTANCE")
            .is_ok_and(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"))
        {
            return Some(Self {
                handle: std::ptr::null_mut(),
            });
        }

        let mutex_id = match std::env::var("GITNEST_INSTANCE_ID") {
            Ok(raw) if !raw.trim().is_empty() => {
                let clean: String = raw
                    .trim()
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
                    .collect();
                format!("Local\\GitNestDesktopSingleInstance_{clean}\0")
            }
            _ => "Local\\GitNestDesktopSingleInstance\0".to_string(),
        };
        let name: Vec<u16> = mutex_id.encode_utf16().collect();
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            return Some(Self { handle });
        }
        let err = unsafe { GetLastError() };
        if err == ERROR_ALREADY_EXISTS {
            unsafe {
                CloseHandle(handle);
            }
            return None;
        }
        Some(Self { handle })
    }
}

#[cfg(windows)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.handle);
            }
        }
    }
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
    let w = nums[2].max(680) as u32;
    let h = nums[3].max(520) as u32;
    Some((nums[0], nums[1], w, h))
}

fn window_bounds_visible_on_displays(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    display_rects: &[(i32, i32, i32, i32)],
) -> bool {
    if display_rects.is_empty() {
        return true;
    }
    let right = x.saturating_add(width);
    let bottom = y.saturating_add(height);
    display_rects.iter().any(|&(dx, dy, dw, dh)| {
        let d_right = dx.saturating_add(dw);
        let d_bottom = dy.saturating_add(dh);
        let overlap_w = right.min(d_right).saturating_sub(x.max(dx));
        let overlap_h = bottom.min(d_bottom).saturating_sub(y.max(dy));
        overlap_w >= 120 && overlap_h >= 80
    })
}

fn main() {
    #[cfg(windows)]
    let _single_instance = match SingleInstanceGuard::acquire() {
        Some(guard) => guard,
        None => return,
    };

    let win_title = std::env::var("GITNEST_WINDOW_TITLE")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "GitNest".to_string());
    let env_bounds = parse_env_window_bounds();
    let debug_boot = std::sync::Arc::new(std::sync::Mutex::new(
        debug_bridge::maybe_start_debug_server(win_title.clone()),
    ));

    let runtime = WorkspaceRuntime::bootstrap().expect("无法启动 GitNest 核心运行时");
    let saved_window_state = runtime.storage().load_window_state();

    application()
        .with_assets(assets::Assets)
        .run(move |cx| {
            init(cx);
            gpui_kit::component::set_locale("zh-CN");
            // DESIGN.md 57：Tooltip 至少稳定悬停 300ms 后显示（统一 380ms），连续移入平滑衔接 240ms
            cx.set_global(
                gpui_kit::component::tooltip::TooltipDefaults::new()
                    .with_show_delay(std::time::Duration::from_millis(380))
                    .with_grace_period(std::time::Duration::from_millis(240)),
            );

            let display_rects: Vec<(i32, i32, i32, i32)> = cx
                .displays()
                .into_iter()
                .map(|d| {
                    let b = d.bounds();
                    (
                        f32::from(b.origin.x).round() as i32,
                        f32::from(b.origin.y).round() as i32,
                        f32::from(b.size.width).round() as i32,
                        f32::from(b.size.height).round() as i32,
                    )
                })
                .collect();

            let (window_bounds, min_w, min_h) = if let Some((x, y, w, h)) = env_bounds {
                let b = Bounds::new(
                    point(px(x as f32), px(y as f32)),
                    size(px(w as f32), px(h as f32)),
                );
                (
                    WindowBounds::Windowed(b),
                    1080_u32.min(w).max(680) as f32,
                    680_u32.min(h).max(520) as f32,
                )
            } else if let Some(st) = &saved_window_state {
                let w = st.bounds.width.max(680);
                let h = st.bounds.height.max(520);
                let x = st.bounds.x;
                let y = st.bounds.y;
                let mw = 1080_u32.min(w).max(680) as f32;
                let mh = 680_u32.min(h).max(520) as f32;
                if window_bounds_visible_on_displays(x, y, w as i32, h as i32, &display_rects) {
                    let b = Bounds::new(
                        point(px(x as f32), px(y as f32)),
                        size(px(w as f32), px(h as f32)),
                    );
                    let wb = if st.maximized {
                        WindowBounds::Maximized(b)
                    } else {
                        WindowBounds::Windowed(b)
                    };
                    (wb, mw, mh)
                } else {
                    (
                        WindowBounds::Windowed(Bounds::centered(
                            None,
                            size(px(1440.), px(900.)),
                            cx,
                        )),
                        1080.0,
                        680.0,
                    )
                }
            } else {
                (
                    WindowBounds::Windowed(Bounds::centered(None, size(px(1440.), px(900.)), cx)),
                    1080.0,
                    680.0,
                )
            };

            let options = WindowOptions {
                window_bounds: Some(window_bounds),
                window_min_size: Some(size(px(min_w), px(min_h))),
                ..TitleBar::window_options()
            };

            let rt = runtime.clone();
            let title_for_win = win_title.clone();
            let dbg_cell = std::sync::Arc::clone(&debug_boot);
            open_window(options, cx, move |window, cx| {
                window.set_window_title(&title_for_win);
                let taken_dbg = dbg_cell.lock().ok().and_then(|mut g| g.take());
                cx.new(|cx| {
                    let mut app = GitNestApp::new(rt, window, cx);
                    if let Some((handle, cmd_rx)) = taken_dbg {
                        app.attach_debug_bridge(handle, cmd_rx, window, cx);
                    }
                    app
                })
            })
            .detach_and_log_err(cx);
        });
}
