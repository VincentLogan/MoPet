use super::{FocusResult, PlatformOps, WindowHint};

pub struct Windows;
impl PlatformOps for Windows {
    fn focus_window(&self, _hint: &WindowHint) -> FocusResult {
        FocusResult::unavailable("Windows 窗口聚焦尚未接入。")
    }
}
