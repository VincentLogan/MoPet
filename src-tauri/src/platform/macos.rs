use super::{FocusResult, PlatformOps, WindowHint};

pub struct MacOs;
impl PlatformOps for MacOs {
    fn focus_window(&self, _hint: &WindowHint) -> FocusResult {
        FocusResult::unavailable("macOS 窗口聚焦尚未接入。")
    }

    fn autostart_enabled(&self) -> bool {
        false
    }

    fn set_autostart(&self, _enabled: bool) -> Result<(), String> {
        Err("macOS 开机自动启动尚未接入。".into())
    }
}
