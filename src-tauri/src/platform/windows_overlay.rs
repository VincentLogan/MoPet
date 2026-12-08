use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

use tauri::{Manager, WebviewWindow};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::ClientToScreen,
    UI::WindowsAndMessaging::{
        GetClientRect, GetCursorPos, GetWindowLongPtrW, IsWindow, IsWindowVisible,
        SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOSIZE, SWP_NOZORDER, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    },
};

use super::geometry::{drag_captures_cursor, hit_test};
use crate::InputRect;

#[derive(Default)]
struct Regions {
    rects: Vec<InputRect>,
    viewport: (u32, u32),
}

#[derive(Default)]
pub struct OverlayInput {
    regions: Mutex<Regions>,
    suppressed: AtomicBool,
}

impl OverlayInput {
    pub fn set_regions(&self, rects: Vec<InputRect>, width: u32, height: u32) {
        *self.regions.lock().unwrap() = Regions {
            rects,
            viewport: (width, height),
        };
    }

    pub fn suppress(&self, suppressed: bool) {
        self.suppressed.store(suppressed, Ordering::Relaxed);
    }

    fn hits(&self, hwnd: HWND) -> bool {
        if self.suppressed.load(Ordering::Relaxed) {
            return false;
        }
        let regions = self.regions.lock().unwrap();
        if regions.rects.is_empty() || unsafe { IsWindowVisible(hwnd) } == 0 {
            return false;
        }
        if drag_captures_cursor(&regions.rects, regions.viewport) {
            return true;
        }
        let mut cursor = POINT::default();
        let mut origin = POINT::default();
        let mut client = RECT::default();
        // The window is per-monitor DPI aware; all three Win32 coordinates are physical pixels.
        let visible = unsafe {
            GetCursorPos(&mut cursor) != 0
                && ClientToScreen(hwnd, &mut origin) != 0
                && GetClientRect(hwnd, &mut client) != 0
        };
        visible
            && hit_test(
                &regions.rects,
                regions.viewport,
                (origin.x, origin.y),
                (client.right, client.bottom),
                (cursor.x, cursor.y),
            )
    }
}

fn set_passthrough(window: &WebviewWindow, ignore: bool) -> tauri::Result<()> {
    window.set_ignore_cursor_events(ignore)?;
    let hwnd = window.hwnd()?.0 as HWND;
    // Tao can recalculate the extended styles when toggling cursor passthrough.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let requested = style | (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) as isize;
        if style != requested {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, requested);
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            );
        }
    }
    Ok(())
}

pub fn configure(window: &WebviewWindow, input: Arc<OverlayInput>) -> tauri::Result<()> {
    set_passthrough(window, true)?;
    window.show()?;
    set_passthrough(window, true)?;
    let handle = window.hwnd()?.0 as usize;
    let window = window.clone();
    thread::spawn(move || {
        let hwnd = handle as HWND;
        let mut previous_hit = false;
        while unsafe { IsWindow(hwnd) } != 0 {
            let hit = input.hits(hwnd);
            if hit != previous_hit {
                let app = window.app_handle().clone();
                let window = window.clone();
                if app
                    .run_on_main_thread(move || {
                        let _ = set_passthrough(&window, !hit);
                    })
                    .is_err()
                {
                    break;
                }
                previous_hit = hit;
            }
            thread::sleep(Duration::from_millis(30));
        }
    });
    Ok(())
}
