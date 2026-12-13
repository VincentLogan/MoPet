use std::{
    collections::{HashMap, HashSet},
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use crate::state::Task;

use super::{
    macos_windows,
    matching::{
        client_identity, codex_thread_uri, identity_matches, match_desktop, match_window,
        window_id, MatchError, ProcessIdentity, Window, BROWSERS,
    },
    FocusResult, PlatformOps, WindowHint,
};

pub struct MacOs;

const TERMINALS: &[&str] = &[
    "terminal",
    "iterm",
    "iterm2",
    "wezterm",
    "alacritty",
    "kitty",
    "ghostty",
    "warp",
    "hyper",
    "code",
    "cursor",
];
const SHELLS: &[&str] = &["zsh", "bash", "fish", "sh", "login"];

struct Process {
    parent: u32,
    command: String,
}

fn processes() -> HashMap<u32, Process> {
    // comm contains the executable, without arguments or environment variables.
    let Ok(output) = Command::new("/bin/ps")
        .args(["-axo", "pid=,ppid=,comm="])
        .output()
    else {
        return HashMap::new();
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|row| {
            let (pid, tail) = row.trim_start().split_once(char::is_whitespace)?;
            let (parent, command) = tail.trim_start().split_once(char::is_whitespace)?;
            Some((
                pid.parse().ok()?,
                Process {
                    parent: parent.parse().ok()?,
                    command: command.trim().into(),
                },
            ))
        })
        .collect()
}

fn ancestors(mut pid: u32, processes: &HashMap<u32, Process>) -> Vec<u32> {
    let mut chain = Vec::new();
    while pid != 0 && !chain.contains(&pid) {
        chain.push(pid);
        pid = processes.get(&pid).map_or(0, |process| process.parent);
    }
    chain
}

fn basename(command: &str) -> &str {
    Path::new(command)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(command)
}

pub fn process_alive(pid: u32) -> bool {
    Command::new("/bin/ps")
        .args(["-p", &pid.to_string(), "-o", "pid="])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

pub fn bind_cli(tasks: &mut [(PathBuf, Task)]) {
    let eligible = |task: &Task| {
        task.window_hint
            .as_ref()
            .is_some_and(|hint| hint.pid.is_none() && (task.source == "cli" || hint.detect_cli))
    };
    if !tasks.iter().any(|(_, task)| eligible(task)) {
        return;
    }
    let processes = processes();
    let mut candidates: HashMap<&str, Vec<u32>> = HashMap::new();
    for (&pid, process) in &processes {
        let agent = match basename(&process.command) {
            "agy" => "antigravity",
            "codex" | "codex-aarch64-apple-darwin" | "codex-x86_64-apple-darwin" => "codex",
            "claude" => "claude",
            "dsh" | "deepseek-harness" => "deepseek",
            _ => continue,
        };
        if ancestors(process.parent, &processes).iter().any(|parent| {
            processes.get(parent).is_some_and(|item| {
                let name = basename(&item.command);
                identity_matches(name, SHELLS) || identity_matches(name, TERMINALS)
            })
        }) {
            candidates.entry(agent).or_default().push(pid);
        }
    }
    let mut unique = HashMap::new();
    let mut used: HashSet<u32> = tasks
        .iter()
        .filter_map(|(_, task)| task.window_hint.as_ref()?.pid)
        .collect();
    for (index, (_, task)) in tasks
        .iter()
        .enumerate()
        .filter(|(_, (_, task))| eligible(task))
    {
        unique
            .entry(task.agent_id.clone())
            .and_modify(|index| *index = None)
            .or_insert(Some(index));
    }
    for (agent, index) in unique {
        let Some((pids, index)) = candidates.get(agent.as_str()).zip(index) else {
            continue;
        };
        let [pid] = pids.as_slice() else {
            continue;
        };
        if used.insert(*pid) {
            let task = &mut tasks[index].1;
            if let Some(hint) = task.window_hint.as_mut() {
                hint.pid = Some(*pid);
                task.source = "cli".into();
            }
        }
    }
}

fn open(args: &[&str]) -> bool {
    Command::new("/usr/bin/open")
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn focus_named_window(window: &Window) -> bool {
    if window.title.is_empty() {
        return false;
    }
    // Pass the title as data. System Events needs the user's Accessibility approval.
    let script = r#"
on run argv
    set selectedPID to item 1 of argv as integer
    set selectedTitle to item 2 of argv
    tell application "System Events"
        tell (first application process whose unix id is selectedPID)
            set selectedWindow to first window whose name is selectedTitle
            if exists attribute "AXMinimized" of selectedWindow then
                set value of attribute "AXMinimized" of selectedWindow to false
            end if
            set frontmost to true
            perform action "AXRaise" of selectedWindow
        end tell
    end tell
end run"#;
    Command::new("/usr/bin/osascript")
        .args(["-e", script, "--", &window.pid.to_string(), &window.title])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn focus_app(window: &Window, processes: &HashMap<u32, Process>) -> bool {
    let bundle = processes
        .get(&window.pid)
        .and_then(|process| {
            Path::new(&process.command)
                .ancestors()
                .find(|path| path.extension().is_some_and(|ext| ext == "app"))
        })
        .and_then(Path::to_str);
    bundle.is_some_and(|app| open(&["-a", app]))
        || (!window.class.is_empty() && open(&["-a", &window.class]))
}

fn launch(hint: &WindowHint) -> FocusResult {
    let configured = hint
        .launch_command
        .as_deref()
        .map(str::trim)
        .filter(|cmd| !cmd.is_empty());
    let launched = if let Some(command) = configured {
        Command::new("/bin/sh")
            .args(["-lc", command])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
    } else {
        let names: &[&str] = match hint.agent_id.as_deref() {
            Some("antigravity") => &["Antigravity", "Antigravity IDE"],
            Some("codex") => &["Codex", "ChatGPT"],
            Some("claude") => &["Claude", "Claude Code"],
            Some("deepseek") => &["DeepSeek Harness", "DeepSeek"],
            _ => &[],
        };
        names.iter().any(|name| open(&["-a", name]))
    };
    if launched {
        FocusResult {
            focused: false,
            launched: true,
            message: "已请求打开桌面客户端。".into(),
        }
    } else {
        FocusResult::unavailable("找不到对应桌面客户端，可在控制台补充启动命令。")
    }
}

fn launch_agent_path() -> Result<PathBuf, String> {
    env::var_os("HOME")
        .map(PathBuf::from)
        .map(|home| home.join("Library/LaunchAgents/io.github.vincentlogan.mopet.plist"))
        .ok_or_else(|| "无法定位当前用户的登录启动目录。".into())
}

fn xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

impl PlatformOps for MacOs {
    fn focus_window(&self, hint: &WindowHint) -> FocusResult {
        if let Some(uri) = hint
            .desktop_conversation_id
            .as_deref()
            .and_then(codex_thread_uri)
        {
            if open(&[&uri]) {
                return FocusResult {
                    focused: false,
                    launched: true,
                    message: "已请求打开 Codex 对话。".into(),
                };
            }
        }
        let processes = processes();
        let mut identities = HashMap::new();
        let windows: Vec<Window> = macos_windows::windows(false)
            .into_iter()
            .map(|item| item.window)
            .filter(|window| {
                let identity = identities
                    .entry(window.pid)
                    .or_insert_with(|| ProcessIdentity {
                        executable: processes
                            .get(&window.pid)
                            .map(|p| basename(&p.command).to_owned())
                            .unwrap_or_default(),
                        ..Default::default()
                    });
                !identity.matches(BROWSERS) && !identity_matches(&window.class, BROWSERS)
            })
            .collect();
        let ancestry = hint
            .pid
            .map(|pid| ancestors(pid, &processes))
            .unwrap_or_default();
        let matched =
            if let Some(client) = client_identity(hint.agent_id.as_deref()).filter(|_| !hint.cli) {
                let stacking: Vec<_> = windows
                    .iter()
                    .rev()
                    .filter_map(|w| window_id(&w.id))
                    .collect();
                match_desktop(&windows, hint, &client, &identities, &stacking)
                    .ok_or(MatchError::Missing)
            } else {
                match_window(&windows, hint, &ancestry)
            };
        let window = match matched {
            Ok(window) => window,
            Err(MatchError::Missing) if !hint.cli => return launch(hint),
            Err(_) => {
                return FocusResult::unavailable(
                    "无法唯一定位终端，可在控制台补充窗口标题关键字。",
                );
            }
        };
        let exact_terminal = hint.cli
            && windows
                .iter()
                .any(|other| other.pid == window.pid && other.id != window.id);
        let focused = if exact_terminal {
            focus_named_window(window)
        } else {
            focus_app(window, &processes)
        };
        if focused {
            FocusResult {
                focused: true,
                launched: false,
                message: "已请求切换到对应应用。".into(),
            }
        } else if exact_terminal {
            FocusResult::unavailable(
                "无法切换到指定终端窗口，请检查 MoPet 的辅助功能与自动化权限。",
            )
        } else {
            FocusResult::unavailable("无法切换到对应应用。")
        }
    }

    fn fullscreen_active(&self) -> bool {
        macos_windows::fullscreen_active()
    }

    fn autostart_enabled(&self) -> bool {
        launch_agent_path().is_ok_and(|path| path.is_file())
    }

    fn set_autostart(&self, enabled: bool) -> Result<(), String> {
        let path = launch_agent_path()?;
        if !enabled {
            return fs::remove_file(path)
                .or_else(|error| {
                    if error.kind() == std::io::ErrorKind::NotFound {
                        Ok(())
                    } else {
                        Err(error)
                    }
                })
                .map_err(|error| error.to_string());
        }
        let exe = env::current_exe().map_err(|error| error.to_string())?;
        let bundle = exe
            .ancestors()
            .find(|path| path.extension().is_some_and(|ext| ext == "app"))
            .and_then(Path::to_str)
            .ok_or_else(|| "请从 MoPet.app 启动后设置开机自启。".to_owned())?;
        fs::create_dir_all(path.parent().unwrap()).map_err(|error| error.to_string())?;
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>Label</key><string>io.github.vincentlogan.mopet</string>
<key>ProgramArguments</key><array><string>/usr/bin/open</string><string>-g</string><string>-a</string><string>{}</string></array>
<key>RunAtLoad</key><true/>
</dict></plist>"#,
            xml(bundle)
        );
        let staged = path.with_extension("tmp");
        fs::write(&staged, plist)
            .and_then(|()| fs::rename(staged, path))
            .map_err(|error| error.to_string())
    }
}
