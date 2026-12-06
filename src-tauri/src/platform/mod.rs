use serde::{Deserialize, Serialize};

#[cfg(target_os = "linux")]
mod linux_x11;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WindowHint {
    pub pid: Option<u32>,
    pub title: Option<String>,
    pub workspace_path: Option<String>,
    pub terminal_mux: Option<String>,
}

#[derive(Serialize)]
pub struct FocusResult {
    pub focused: bool,
    pub message: String,
}

impl FocusResult {
    pub fn unavailable(message: impl Into<String>) -> Self {
        Self {
            focused: false,
            message: message.into(),
        }
    }
}

pub trait PlatformOps: Send + Sync {
    fn focus_window(&self, hint: &WindowHint) -> FocusResult;
    fn fullscreen_active(&self) -> bool {
        false
    }
}

pub fn current() -> Box<dyn PlatformOps> {
    #[cfg(target_os = "linux")]
    return Box::new(linux_x11::LinuxX11);
    #[cfg(target_os = "macos")]
    return Box::new(macos::MacOs);
    #[cfg(target_os = "windows")]
    return Box::new(windows::Windows);
}
