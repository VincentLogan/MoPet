use serde::{Deserialize, Serialize};

#[cfg(any(target_os = "windows", target_os = "macos", test))]
mod geometry;
#[cfg(target_os = "linux")]
mod linux_autostart;
#[cfg(target_os = "linux")]
mod linux_launch;
#[cfg(target_os = "linux")]
mod linux_x11;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub mod macos_overlay;
#[cfg(target_os = "macos")]
mod macos_windows;
#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
mod matching;
#[cfg(target_os = "linux")]
pub mod process;
#[cfg(unix)]
pub mod unix_instance;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub mod windows_instance;
#[cfg(target_os = "windows")]
mod windows_launch;
#[cfg(target_os = "windows")]
pub mod windows_overlay;
#[cfg(target_os = "windows")]
mod windows_process;
#[cfg(target_os = "windows")]
pub mod windows_quota;

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WindowHint {
    pub pid: Option<u32>,
    pub title: Option<String>,
    pub workspace_path: Option<String>,
    pub terminal_mux: Option<String>,
    #[serde(skip)]
    pub agent_id: Option<String>,
    #[serde(skip)]
    pub desktop_conversation_id: Option<String>,
    #[serde(skip)]
    pub cli: bool,
    #[serde(skip)]
    pub detect_cli: bool,
    #[serde(skip)]
    pub terminal_match: Option<String>,
    #[serde(skip)]
    pub launch_command: Option<String>,
    #[serde(skip)]
    pub project_name: Option<String>,
}

#[derive(Serialize)]
pub struct FocusResult {
    pub focused: bool,
    pub launched: bool,
    pub message: String,
}

impl FocusResult {
    pub fn unavailable(message: impl Into<String>) -> Self {
        Self {
            focused: false,
            launched: false,
            message: message.into(),
        }
    }
}

pub trait PlatformOps: Send + Sync {
    fn focus_window(&self, hint: &WindowHint) -> FocusResult;
    fn fullscreen_active(&self) -> bool {
        false
    }
    fn autostart_enabled(&self) -> bool {
        false
    }
    fn set_autostart(&self, _enabled: bool) -> Result<(), String> {
        Err("当前平台暂不支持开机自动启动。".into())
    }
    fn raise_own_window(&self, _title_fragment: &str) {}
}

pub fn process_alive(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    return process::alive(pid);
    #[cfg(target_os = "windows")]
    return windows::process_alive(pid);
    #[cfg(target_os = "macos")]
    return macos::process_alive(pid);
}

#[cfg(target_os = "macos")]
pub use macos::bind_cli;
#[cfg(target_os = "windows")]
pub use windows::bind_cli;

pub fn current() -> Box<dyn PlatformOps> {
    #[cfg(target_os = "linux")]
    return Box::new(linux_x11::LinuxX11);
    #[cfg(target_os = "macos")]
    return Box::new(macos::MacOs);
    #[cfg(target_os = "windows")]
    return Box::new(windows::Windows);
}
