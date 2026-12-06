use super::{FocusResult, PlatformOps, WindowHint};

pub struct MacOs;
impl PlatformOps for MacOs {
    fn focus_window(&self, _hint: &WindowHint) -> FocusResult {
        FocusResult::unavailable("macOS 窗口聚焦尚未接入。")
    }
}
