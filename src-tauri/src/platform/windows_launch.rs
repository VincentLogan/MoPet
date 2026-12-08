use std::{
    env,
    ffi::OsStr,
    io,
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::PathBuf,
    process::{Command, Stdio},
    ptr::{null, null_mut},
};

use walkdir::WalkDir;
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
    System::{
        Registry::{
            RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegSetValueExW,
            HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
        },
        Threading::CREATE_NO_WINDOW,
    },
    UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
};

use super::{windows::wide, FocusResult, WindowHint};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "MoPet";

pub fn open(target: impl AsRef<OsStr>) -> bool {
    let target = wide(target);
    unsafe {
        ShellExecuteW(
            null_mut(),
            null(),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        ) as isize
            > 32
    }
}

fn launched() -> FocusResult {
    FocusResult {
        focused: false,
        launched: true,
        message: "已请求启动桌面客户端。".into(),
    }
}

fn launch_configured(command: &str) -> io::Result<()> {
    let shell = env::var_os("SystemRoot")
        .map(PathBuf::from)
        .map(|root| root.join("System32/cmd.exe"))
        .unwrap_or_else(|| PathBuf::from("cmd.exe"));
    Command::new(shell)
        .args(["/D", "/S", "/C"])
        // This is the user's explicit shell command from the agent settings.
        .raw_arg(format!("\"{command}\""))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}

pub fn launch(hint: &WindowHint) -> FocusResult {
    if let Some(command) = hint
        .launch_command
        .as_deref()
        .map(str::trim)
        .filter(|cmd| !cmd.is_empty())
    {
        return match launch_configured(command) {
            Ok(()) => launched(),
            Err(error) => {
                FocusResult::unavailable(format!("无法运行已配置的启动命令（{error}）。"))
            }
        };
    }
    let (programs, shortcuts): (&[&str], &[&str]) = match hint.agent_id.as_deref() {
        Some("antigravity") => (&["Antigravity.exe"], &["Antigravity", "Google Antigravity"]),
        Some("codex") => (
            &["Codex Desktop.exe", "codex-desktop.exe", "ChatGPT.exe"],
            &["Codex", "Codex Desktop", "ChatGPT"],
        ),
        Some("claude") => (
            &[
                "Claude Desktop.exe",
                "claude-desktop.exe",
                "Anthropic Claude.exe",
            ],
            &["Claude", "Claude Desktop", "Anthropic Claude"],
        ),
        Some("deepseek") => (
            &[
                "DSH Desktop.exe",
                "dsh-desktop.exe",
                "DeepSeek Harness.exe",
                "DeepSeek.exe",
            ],
            &[
                "DeepSeek",
                "DeepSeek Desktop",
                "DeepSeek Harness",
                "DSH Desktop",
            ],
        ),
        _ => return FocusResult::unavailable("找不到对应桌面客户端。"),
    };
    let path = env::var_os("PATH").unwrap_or_default();
    let path_candidates = env::split_paths(&path)
        .flat_map(|dir| programs.iter().map(move |program| dir.join(program)));
    let install_roots = env::var_os("LOCALAPPDATA")
        .map(|value| PathBuf::from(value).join("Programs"))
        .into_iter()
        .chain(
            ["ProgramFiles", "ProgramFiles(x86)"]
                .into_iter()
                .filter_map(env::var_os)
                .map(PathBuf::from),
        );
    let common_installed_name = match hint.agent_id.as_deref() {
        Some("codex") => Some("Codex.exe"),
        Some("claude") => Some("Claude.exe"),
        _ => None,
    };
    let installations = install_roots.flat_map(|root| {
        shortcuts.iter().flat_map(move |name| {
            let directory = root.join(name);
            programs
                .iter()
                .copied()
                .chain(common_installed_name)
                .map(move |program| directory.join(program))
        })
    });
    for executable in path_candidates.chain(installations) {
        if executable.is_file() && open(executable) {
            return launched();
        }
    }
    for root in ["APPDATA", "ProgramData"]
        .into_iter()
        .filter_map(env::var_os)
    {
        let menu = PathBuf::from(root).join("Microsoft/Windows/Start Menu/Programs");
        let entries = WalkDir::new(menu)
            .max_depth(4)
            .follow_links(false)
            .into_iter()
            .filter_map(Result::ok);
        for entry in entries.filter(|entry| entry.file_type().is_file()) {
            let path = entry.path();
            if path
                .extension()
                .and_then(OsStr::to_str)
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
                && path
                    .file_stem()
                    .and_then(OsStr::to_str)
                    .is_some_and(|name| {
                        shortcuts.iter().any(|item| item.eq_ignore_ascii_case(name))
                    })
                && open(path)
            {
                return launched();
            }
        }
    }
    FocusResult::unavailable("找不到对应桌面客户端，可在控制台补充启动命令。")
}

pub fn autostart_enabled() -> bool {
    let path = wide(RUN_KEY);
    let name = wide(RUN_VALUE);
    let mut bytes = 0;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            &mut bytes,
        )
    };
    status == ERROR_SUCCESS && bytes > 2
}

pub fn set_autostart(enabled: bool) -> Result<(), String> {
    let path = wide(RUN_KEY);
    let name = wide(RUN_VALUE);
    let mut key = null_mut();
    let command = if enabled {
        let executable = env::current_exe().map_err(|error| error.to_string())?;
        let command: Vec<u16> = std::iter::once(b'"' as u16)
            .chain(executable.as_os_str().encode_wide())
            .chain([b'"' as u16, 0])
            .collect();
        Some(command)
    } else {
        None
    };
    let result = unsafe {
        let status = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            0,
            null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            null(),
            &mut key,
            null_mut(),
        );
        if status != ERROR_SUCCESS {
            status
        } else {
            let status = if let Some(command) = &command {
                RegSetValueExW(
                    key,
                    name.as_ptr(),
                    0,
                    REG_SZ,
                    command.as_ptr().cast(),
                    (command.len() * 2) as u32,
                )
            } else {
                RegDeleteValueW(key, name.as_ptr())
            };
            RegCloseKey(key);
            status
        }
    };
    if result == ERROR_SUCCESS || (!enabled && result == ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(result as i32).to_string())
    }
}
