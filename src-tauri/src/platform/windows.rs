use std::{
    collections::HashMap,
    ffi::OsStr,
    mem::size_of,
    os::windows::{
        ffi::OsStrExt,
        io::{FromRawHandle, OwnedHandle},
    },
    ptr::null_mut,
};

use windows_sys::Win32::{
    Foundation::{HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, RECT},
    Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONULL},
    System::Threading::{AttachThreadInput, GetCurrentThreadId},
    UI::{
        Shell::{
            SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE,
            QUNS_RUNNING_D3D_FULL_SCREEN,
        },
        WindowsAndMessaging::{
            BringWindowToTop, EnumWindows, GetClassNameW, GetDesktopWindow, GetForegroundWindow,
            GetShellWindow, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
            IsWindowVisible, PeekMessageW, SetForegroundWindow, ShowWindowAsync, MSG, PM_NOREMOVE,
            SW_RESTORE,
        },
    },
};

use super::{
    matching::{
        client_identity, codex_thread_uri, match_desktop, match_window, window_id,
        windows_window_class, MatchError, ProcessIdentity, Window,
    },
    windows_launch, windows_process, FocusResult, PlatformOps, WindowHint,
};

pub use windows_process::{bind_cli, process_alive};

pub struct Windows;

pub(super) fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value
        .as_ref()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub(super) fn owned_handle(handle: HANDLE) -> Option<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return None;
    }
    // Each caller passes a newly acquired, independently owned kernel handle.
    Some(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn window_title(hwnd: HWND) -> String {
    let mut title = [0u16; 1024];
    let length = unsafe { GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32) };
    String::from_utf16_lossy(&title[..length.max(0) as usize])
}

fn window_class(hwnd: HWND) -> String {
    let mut class = [0u16; 256];
    let length = unsafe { GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32) };
    String::from_utf16_lossy(&class[..length.max(0) as usize])
}

fn window_pid(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    pid
}

fn windows() -> Vec<Window> {
    unsafe extern "system" fn collect(hwnd: HWND, state: LPARAM) -> i32 {
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return 1;
        }
        let title = window_title(hwnd);
        if !title.is_empty() {
            // EnumWindows invokes this callback synchronously, with the Vec alive for the traversal.
            let windows = unsafe { &mut *(state as *mut Vec<Window>) };
            windows.push(Window {
                id: format!("0x{:x}", hwnd as usize),
                pid: window_pid(hwnd),
                title,
                class: window_class(hwnd),
            });
        }
        1
    }
    let mut result = Vec::new();
    unsafe {
        EnumWindows(Some(collect), (&mut result as *mut Vec<Window>) as LPARAM);
    }
    result
}

fn raise(hwnd: HWND) -> bool {
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindowAsync(hwnd, SW_RESTORE);
        }
        if SetForegroundWindow(hwnd) != 0 || GetForegroundWindow() == hwnd {
            return true;
        }
        let caller = GetCurrentThreadId();
        let foreground = GetWindowThreadProcessId(GetForegroundWindow(), null_mut());
        let target = GetWindowThreadProcessId(hwnd, null_mut());
        // The async Tauri command may be running on a thread with no message queue.
        PeekMessageW(&mut MSG::default(), null_mut(), 0, 0, PM_NOREMOVE);
        let peers = [foreground, if target == foreground { 0 } else { target }];
        let attached = peers.map(|thread| {
            thread != 0 && thread != caller && AttachThreadInput(caller, thread, 1) != 0
        });
        BringWindowToTop(hwnd);
        let focused = SetForegroundWindow(hwnd) != 0 || GetForegroundWindow() == hwnd;
        for (thread, attached) in peers.into_iter().zip(attached).rev() {
            if attached {
                AttachThreadInput(caller, thread, 0);
            }
        }
        focused
    }
}

fn hwnd(window: &Window) -> Option<HWND> {
    window_id(&window.id).map(|id| id as usize as HWND)
}

impl PlatformOps for Windows {
    fn focus_window(&self, hint: &WindowHint) -> FocusResult {
        if let Some(uri) = hint
            .desktop_conversation_id
            .as_deref()
            .and_then(codex_thread_uri)
        {
            if windows_launch::open(&uri) {
                return FocusResult {
                    focused: false,
                    launched: true,
                    message: "已请求打开 Codex 对话。".into(),
                };
            }
        }
        let mut windows = windows();
        let mut identities = HashMap::new();
        windows.retain_mut(|window| {
            let identity = identities
                .entry(window.pid)
                .or_insert_with(|| ProcessIdentity {
                    executable: windows_process::image_name(window.pid).unwrap_or_default(),
                    ..Default::default()
                });
            let Some(class) = windows_window_class(&window.class, identity) else {
                return false;
            };
            window.class = class;
            true
        });
        let ancestry = hint
            .pid
            .map(|pid| windows_process::ancestors(pid, &windows_process::snapshot()))
            .unwrap_or_default();
        let desktop = client_identity(hint.agent_id.as_deref()).filter(|_| !hint.cli);
        let matched = if let Some(client) = &desktop {
            let stacking: Vec<_> = windows
                .iter()
                .rev()
                .filter_map(|window| window_id(&window.id))
                .collect();
            match_desktop(&windows, hint, client, &identities, &stacking)
                .or_else(|| {
                    match_window(&windows, hint, &ancestry)
                        .ok()
                        .filter(|window| ancestry.contains(&window.pid))
                })
                .ok_or(MatchError::Missing)
        } else {
            match_window(&windows, hint, &ancestry)
        };
        match matched {
            Ok(window) if hwnd(window).is_some_and(raise) => FocusResult {
                focused: true,
                launched: false,
                message: "已切换到对应窗口。".into(),
            },
            Ok(_) => FocusResult::unavailable("Windows 未授予前台焦点，请从任务栏切换到对应窗口。"),
            Err(MatchError::Ambiguous) => {
                FocusResult::unavailable("找到多个终端窗口，可在控制台补充窗口标题关键字。")
            }
            Err(MatchError::Missing) if !hint.cli => windows_launch::launch(hint),
            Err(MatchError::Missing) => {
                FocusResult::unavailable("找不到对应终端，可在控制台补充窗口标题关键字。")
            }
        }
    }

    fn fullscreen_active(&self) -> bool {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_null()
                || hwnd == GetShellWindow()
                || hwnd == GetDesktopWindow()
                || window_pid(hwnd) == std::process::id()
                || matches!(
                    window_class(hwnd).as_str(),
                    "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
                )
            {
                return false;
            }
            let mut status = 0;
            if SHQueryUserNotificationState(&mut status) >= 0
                && matches!(
                    status,
                    QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE
                )
            {
                return true;
            }
            let mut rect = RECT::default();
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL);
            !monitor.is_null()
                && GetWindowRect(hwnd, &mut rect) != 0
                && GetMonitorInfoW(monitor, &mut info) != 0
                && rect.left <= info.rcMonitor.left
                && rect.top <= info.rcMonitor.top
                && rect.right >= info.rcMonitor.right
                && rect.bottom >= info.rcMonitor.bottom
        }
    }

    fn autostart_enabled(&self) -> bool {
        windows_launch::autostart_enabled()
    }

    fn set_autostart(&self, enabled: bool) -> Result<(), String> {
        windows_launch::set_autostart(enabled)
    }

    fn raise_own_window(&self, title_fragment: &str) {
        if let Some(window) = windows()
            .iter()
            .find(|window| {
                window.pid == std::process::id() && window.title.contains(title_fragment)
            })
            .and_then(hwnd)
        {
            raise(window);
        }
    }
}
