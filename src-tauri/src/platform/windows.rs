use super::{FocusResult, PlatformOps, WindowHint};

pub struct Windows;
impl PlatformOps for Windows {
    fn focus_window(&self, _hint: &WindowHint) -> FocusResult {
        FocusResult::unavailable("Windows 窗口聚焦尚未接入。")
    }

    fn autostart_enabled(&self) -> bool {
        false
    }

    fn set_autostart(&self, _enabled: bool) -> Result<(), String> {
        Err("Windows 开机自动启动尚未接入。".into())
    }
}
