use std::{
    collections::HashMap,
    fs,
    path::Path,
    process::{Command, Output, Stdio},
    thread,
    time::Duration,
};

use super::{
    linux_autostart,
    linux_launch::{self, Client},
    process::{self, Mux},
    FocusResult, PlatformOps, WindowHint,
};

pub struct LinuxX11;

struct Window {
    id: String,
    pid: u32,
    title: String,
    class: String,
}

fn command(program: &str, args: &[&str]) -> Result<Output, String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|error| format!("{program} 无法运行（{error}）"))?;
    if output.status.success() {
        Ok(output)
    } else {
        Err(format!(
            "{program} 返回错误（{}）",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

fn parse_window(line: &str) -> Option<Window> {
    // wmctrl -lp uses four fields before the title, which can contain spaces.
    let mut fields = line.split_whitespace();
    let id = fields.next()?.to_owned();
    xid(&id)?;
    fields.next()?;
    let pid = fields.next()?.parse().ok()?;
    fields.next()?;
    Some(Window {
        id,
        pid,
        title: fields.collect::<Vec<_>>().join(" "),
        class: String::new(),
    })
}

fn parse_class(output: &str) -> Option<&str> {
    // Preserve both ICCCM strings, including spaces in the Chromium app instance.
    output.lines().find_map(|line| {
        let (property, value) = line.split_once(" = ")?;
        matches!(property, "WM_CLASS(STRING)" | "WM_CLASS").then_some(value)
    })
}

fn identity_matches(value: &str, identities: &[&str]) -> bool {
    value
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .any(|word| identities.iter().any(|id| word.eq_ignore_ascii_case(id)))
}

#[derive(Default)]
struct ProcessIdentity {
    comm: String,
    executable: String,
}

impl ProcessIdentity {
    fn read(pid: u32) -> Self {
        let comm = fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
        let command = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        Self::from_command(comm, &command)
    }

    fn from_command(comm: String, command: &[u8]) -> Self {
        // Only the executable identifies the app. Arguments can be workspace paths or prompt text.
        let executable = command
            .split(|&byte| byte == 0)
            .next()
            .and_then(|arg| std::str::from_utf8(arg).ok())
            .and_then(|arg| Path::new(arg).file_name())
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        Self { comm, executable }
    }

    fn matches(&self, identities: &[&str]) -> bool {
        identity_matches(&self.comm, identities) || identity_matches(&self.executable, identities)
    }
}

const BROWSERS: &[&str] = &[
    "chrome",
    "chromium",
    "firefox",
    "firefoxdeveloperedition",
    "brave",
    "edge",
    "msedge",
    "opera",
    "vivaldi",
    "librewolf",
    "waterfox",
    "zen",
    "crx",
];
const TERMINALS: &[&str] = &[
    "terminal", "kitty", "alacritty", "konsole", "xterm", "wezterm", "tilix", "ptyxis",
    "ghostty", "terminator", "eterm", "rxvt", "yakuake", "guake",
];

fn match_desktop<'a>(
    windows: &'a [Window],
    hint: &WindowHint,
    client: &Client,
    identities: &HashMap<u32, ProcessIdentity>,
    stacking: &[u64],
) -> Option<&'a Window> {
    let matches = |window: &Window, keyword: &str| {
        let keyword = keyword.trim();
        !keyword.is_empty()
            && window
                .title
                .to_lowercase()
                .contains(&keyword.to_lowercase())
    };
    let preferred = |window: &Window| {
        hint.terminal_match
            .as_deref()
            .is_some_and(|keyword| matches(window, keyword))
    };
    let recognized = |window: &Window| {
        let process = identities.get(&window.pid);
        let browser = identity_matches(&window.class, BROWSERS)
            || (window.class.is_empty()
                && process.is_some_and(|process| process.matches(BROWSERS)));
        !browser
            && (identity_matches(&window.class, client.identities)
                || process.is_some_and(|process| process.matches(client.identities)))
    };
    let mut candidates: Vec<_> = windows
        .iter()
        .filter(|window| {
            window.pid != std::process::id() && (preferred(window) || recognized(window))
        })
        .collect();
    let mut narrow = |filter: &dyn Fn(&Window) -> bool| {
        if candidates.iter().any(|window| filter(window)) {
            candidates.retain(|window| filter(window));
        }
    };
    let title = hint
        .title
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty());
    if let Some(title) = title {
        narrow(&|window| window.title.eq_ignore_ascii_case(title));
        narrow(&|window| matches(window, title));
    }
    let project = hint
        .workspace_path
        .as_deref()
        .and_then(|path| Path::new(path).file_name())
        .and_then(|name| name.to_str());
    for name in [project, hint.project_name.as_deref()]
        .into_iter()
        .flatten()
    {
        if !name.eq_ignore_ascii_case(client.name)
            && !client
                .identities
                .iter()
                .any(|id| name.eq_ignore_ascii_case(id))
        {
            narrow(&|window| matches(window, name));
        }
    }
    narrow(&preferred);
    if let Some(pid) = hint.pid {
        narrow(&|window| window.pid == pid);
    }
    candidates.into_iter().max_by_key(|window| {
        xid(&window.id).and_then(|id| stacking.iter().position(|&value| value == id))
    })
}

#[derive(Debug, PartialEq, Eq)]
enum MatchError {
    Missing,
    Ambiguous,
}

fn match_window<'a>(
    windows: &'a [Window],
    hint: &WindowHint,
    ancestry: &[u32],
) -> Result<&'a Window, MatchError> {
    let normalize = |text: Option<&str>| {
        text.map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_lowercase)
    };
    let title = normalize(hint.title.as_deref());
    let preferred = normalize(hint.terminal_match.as_deref());
    let workspace = hint
        .workspace_path
        .as_deref()
        .and_then(|path| Path::new(path).file_name())
        .and_then(|name| name.to_str());
    let project = normalize(workspace.or(hint.project_name.as_deref())).filter(|name| {
        !matches!(
            name.as_str(),
            "antigravity"
                | "codex"
                | "claude"
                | "claude code"
                | "deepseek"
                | "deepseek harness"
                | "dsh"
        )
    });
    let eligible = || {
        windows
            .iter()
            .filter(|window| window.pid != std::process::id())
    };
    let mut scoped = ancestry.iter().find_map(|pid| {
        let matches: Vec<_> = eligible().filter(|window| window.pid == *pid).collect();
        (!matches.is_empty()).then_some(matches)
    });
    let has_host = scoped.is_some();
    if !has_host {
        scoped = Some(eligible().collect());
    }
    let mut matches = scoped.unwrap_or_default();
    // The configured keyword overrides a built-in client name within the
    // candidate host, and can locate a custom title when there is no PID.
    let preferred_matches: Vec<_> = matches
        .iter()
        .copied()
        .filter(|window| {
            preferred
                .as_ref()
                .is_some_and(|name| window.title.to_lowercase().contains(name))
        })
        .collect();
    if !preferred_matches.is_empty() {
        matches = preferred_matches;
    } else {
        let title_matches: Vec<_> = matches
            .iter()
            .copied()
            .filter(|window| {
                title.as_ref().is_some_and(|title| window.title.to_lowercase().contains(title))
            })
            .collect();
        if !title_matches.is_empty() {
            matches = title_matches;
        } else if !has_host {
            let Some(project) = &project else {
                return Err(MatchError::Missing);
            };
            matches.retain(|window| {
                identity_matches(&window.class, TERMINALS)
                    && window.title.to_lowercase().contains(project)
            });
        }
    }
    if matches.len() > 1 {
        if let Some(project) = &project {
            let selected: Vec<_> = matches
                .iter()
                .copied()
                .filter(|window| window.title.to_lowercase().contains(project))
                .collect();
            if !selected.is_empty() {
                matches = selected;
            }
        }
    }
    if matches.len() > 1 {
        if let Some(title) = &title {
            let exact: Vec<_> = matches
                .iter()
                .copied()
                .filter(|window| window.title.eq_ignore_ascii_case(title))
                .collect();
            if !exact.is_empty() {
                matches = exact;
            }
        }
    }
    match matches.as_slice() {
        [window] => Ok(window),
        [] => Err(MatchError::Missing),
        _ => Err(MatchError::Ambiguous),
    }
}

fn tmux_clients(socket: &str, pane: &str) -> Vec<u32> {
    let Ok(output) = command(
        "tmux",
        &[
            "-S",
            socket,
            "display-message",
            "-p",
            "-t",
            pane,
            "#{session_id}",
        ],
    ) else {
        return vec![];
    };
    let session = String::from_utf8_lossy(&output.stdout);
    let Ok(output) = command(
        "tmux",
        &[
            "-S",
            socket,
            "list-clients",
            "-t",
            session.trim(),
            "-F",
            "#{client_pid}",
        ],
    ) else {
        return vec![];
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.parse().ok())
        .collect()
}

fn focus_mux(mux: &Mux) {
    match mux {
        Mux::Tmux { socket, pane } => {
            let _ = command("tmux", &["-S", socket, "select-window", "-t", pane]);
            let _ = command("tmux", &["-S", socket, "select-pane", "-t", pane]);
        }
        Mux::Kitty { socket, window } => {
            let _ = command(
                "kitty",
                &[
                    "@",
                    "--to",
                    socket,
                    "focus-window",
                    "--match",
                    &format!("id:{window}"),
                ],
            );
        }
    }
}

fn active_window() -> Option<String> {
    let output = command("xprop", &["-root", "_NET_ACTIVE_WINDOW"]).ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let value = text.split_whitespace().next_back()?;
    (value != "0x0" && value.starts_with("0x")).then(|| value.to_owned())
}

fn xid(id: &str) -> Option<u64> {
    u64::from_str_radix(id.strip_prefix("0x")?, 16).ok()
}

fn stacking_order() -> Vec<u64> {
    let Ok(output) = command("xprop", &["-root", "_NET_CLIENT_LIST_STACKING"]) else {
        return vec![];
    };
    String::from_utf8_lossy(&output.stdout)
        .split(|ch: char| ch.is_whitespace() || ch == ',')
        .filter_map(xid)
        .collect()
}

fn wait_for_focus(id: &str, attempts: u32) -> bool {
    let Some(id) = xid(id) else { return false };
    for _ in 0..attempts {
        if active_window().as_deref().and_then(xid) == Some(id) {
            return true;
        }
        thread::sleep(Duration::from_millis(25));
    }
    false
}

fn activate_with_xdotool(id: &str) -> bool {
    let Ok(mut child) = Command::new("xdotool")
        .args(["windowactivate", "--sync", id])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    // --sync alone can wait forever if the WM refuses the activation request.
    let focused = wait_for_focus(id, 20);
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    focused
}

impl PlatformOps for LinuxX11 {
    fn focus_window(&self, hint: &WindowHint) -> FocusResult {
        if let Some(result) = hint
            .desktop_conversation_id
            .as_deref()
            .and_then(linux_launch::open_codex_thread)
        {
            return result;
        }
        let mut windows = match command("wmctrl", &["-lp"]) {
            Ok(output) => String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter_map(parse_window)
                .collect::<Vec<_>>(),
            Err(error) => return FocusResult::unavailable(error),
        };
        let client = linux_launch::client(hint.agent_id.as_deref());
        let ancestry = hint.pid.map(process::ancestors).unwrap_or_default();
        let mux = hint.pid.and_then(process::mux);
        let desktop = client.as_ref().filter(|_| !hint.cli && mux.is_none());
        if desktop.is_some() || !windows.iter().any(|window| ancestry.contains(&window.pid)) {
            for window in &mut windows {
                window.class = command("xprop", &["-id", &window.id, "WM_CLASS"])
                    .ok()
                    .and_then(|output| {
                        parse_class(&String::from_utf8_lossy(&output.stdout)).map(str::to_owned)
                    })
                    .unwrap_or_default();
            }
        }
        let matched = if let Some(client) = desktop {
            let mut identities = HashMap::new();
            for window in &windows {
                identities
                    .entry(window.pid)
                    .or_insert_with(|| ProcessIdentity::read(window.pid));
            }
            match_desktop(&windows, hint, client, &identities, &stacking_order())
                .or_else(|| {
                    let window = match_window(&windows, hint, &ancestry).ok()?;
                    (ancestry.contains(&window.pid)
                        && !identity_matches(&window.class, BROWSERS)
                        && !identities
                            .get(&window.pid)
                            .is_some_and(|process| process.matches(BROWSERS)))
                    .then_some(window)
                })
                .ok_or(MatchError::Missing)
        } else {
            let terminal_id = if hint.cli && mux.is_none() {
                hint.pid.and_then(process::terminal_window_id)
            } else {
                None
            };
            let matched = terminal_id
                .and_then(|id| {
                    windows.iter().find(|window| {
                        xid(&window.id) == Some(id)
                            && (ancestry.contains(&window.pid)
                                || identity_matches(&window.class, TERMINALS))
                    })
                })
                .map_or_else(|| match_window(&windows, hint, &ancestry), Ok);
            if let Some(Mux::Tmux { socket, pane }) = &mux {
                let chains = tmux_clients(socket, pane)
                    .into_iter()
                    .map(process::ancestors);
                let mut clients: Vec<_> = chains
                    .filter_map(|chain| match_window(&windows, hint, &chain).ok())
                    .collect();
                clients.sort_by(|a, b| a.id.cmp(&b.id));
                clients.dedup_by(|a, b| a.id == b.id);
                match clients.as_slice() {
                    [window] => Ok(*window),
                    [] => matched,
                    _ => Err(MatchError::Ambiguous),
                }
            } else {
                matched
            }
        };
        let target = match matched {
            Ok(window) => window,
            Err(MatchError::Missing) => return linux_launch::launch(hint, client.as_ref()),
            Err(MatchError::Ambiguous) => {
                return FocusResult::unavailable(
                    "匹配到多个 X11 窗口。请补充项目名或更具体的窗口标题关键字。",
                )
            }
        };
        let initial = command("wmctrl", &["-ia", &target.id]);
        if (initial.is_ok() && wait_for_focus(&target.id, 10)) || activate_with_xdotool(&target.id)
        {
            if let Some(mux) = &mux {
                focus_mux(mux);
            }
            return FocusResult {
                focused: true,
                launched: false,
                message: "已切换到目标窗口".into(),
            };
        }
        FocusResult::unavailable(
            initial
                .err()
                .unwrap_or_else(|| "窗口管理器未将目标窗口切到前台。".into()),
        )
    }

    fn fullscreen_active(&self) -> bool {
        active_window()
            .and_then(|id| command("xprop", &["-id", &id, "_NET_WM_STATE"]).ok())
            .is_some_and(|output| {
                String::from_utf8_lossy(&output.stdout).contains("_NET_WM_STATE_FULLSCREEN")
            })
    }

    fn autostart_enabled(&self) -> bool {
        linux_autostart::enabled()
    }

    fn set_autostart(&self, enabled: bool) -> Result<(), String> {
        linux_autostart::set_enabled(enabled)
    }

    fn raise_own_window(&self, title_fragment: &str) {
        let Ok(output) = command("wmctrl", &["-lp"]) else {
            return;
        };
        let pid = std::process::id();
        let Some(target) = String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(parse_window)
            .find(|window| window.pid == pid && window.title.contains(title_fragment))
        else {
            return;
        };
        let initial = command("wmctrl", &["-ia", &target.id]);
        if !(initial.is_ok() && wait_for_focus(&target.id, 6)) {
            let _ = activate_with_xdotool(&target.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_new_desktop_classes_and_selects_the_matching_project() {
        let mut windows: Vec<_> = [
            "0x1001 0 111 host Claude Workspace",
            "0x1002 0 112 host Other Project",
            "0x1003 0 113 host DSH Target Workspace",
            "0x1004 0 114 host DSH Target Workspace",
        ]
        .into_iter()
        .filter_map(parse_window)
        .collect();
        windows[0].class = "ClaudeDesktop.com.anthropic.Claude".into();
        windows[1].class = "dsh.DeepSeekHarness".into();
        windows[2].class = "deepseek-harness.DSH".into();
        windows[3].class = "chromium.Chromium".into();
        let identities = HashMap::from([(
            114,
            ProcessIdentity {
                comm: "dsh".into(),
                ..Default::default()
            },
        )]);
        let hint = WindowHint {
            project_name: Some("Target Workspace".into()),
            ..Default::default()
        };
        let dsh = linux_launch::client(Some("deepseek")).unwrap();
        let claude = linux_launch::client(Some("claude")).unwrap();
        assert_eq!(
            match_desktop(
                &windows,
                &hint,
                &dsh,
                &identities,
                &[0x1003, 0x1002, 0x1004]
            )
            .unwrap()
            .id,
            "0x1003"
        );
        assert_eq!(
            match_desktop(&windows, &hint, &claude, &identities, &[])
                .unwrap()
                .id,
            "0x1001"
        );
    }

    #[test]
    fn matches_class_with_spaces_and_process_identity_but_excludes_browsers() {
        let mut windows: Vec<_> = [
            "0x02600004 0 4718 host Vincent ChatGPT",
            "0x02000002 0 1234 host Workspace Example",
            "0x02000003 0 5678 host ChatGPT -- Chromium",
            "0x02000004 0 9012 host Browser with /tmp/Codex open",
        ]
        .into_iter()
        .filter_map(parse_window)
        .collect();
        let class = r#"WM_CLASS(STRING) = "chatgpt (/home/vincent/.config/Codex)", "Chatgpt""#;
        windows[0].class = parse_class(class).unwrap().into();
        assert!(windows[0]
            .class
            .contains("chatgpt (/home/vincent/.config/Codex)"));
        windows[2].class = r#""google-chrome", "Google-chrome""#.into();
        let processes = HashMap::from([
            (
                1234,
                ProcessIdentity::from_command("electron".into(), b"/tmp/Antigravity\0--test"),
            ),
            (
                9012,
                ProcessIdentity::from_command("electron".into(), b"/tmp/other\0/tmp/Codex"),
            ),
        ]);
        let codex = linux_launch::client(Some("codex")).unwrap();
        let gravity = linux_launch::client(Some("antigravity")).unwrap();
        let mut hint = WindowHint {
            title: Some("ChatGPT -- Chromium".into()),
            ..Default::default()
        };
        assert_eq!(
            match_desktop(&windows, &hint, &codex, &processes, &[])
                .unwrap()
                .id,
            windows[0].id
        );
        assert!(match_desktop(&windows[1..], &hint, &codex, &processes, &[]).is_none());
        assert_eq!(
            match_desktop(&windows, &hint, &gravity, &processes, &[])
                .unwrap()
                .id,
            windows[1].id
        );
        hint.terminal_match = Some("Chromium".into());
        assert_eq!(
            match_desktop(&windows, &hint, &codex, &processes, &[])
                .unwrap()
                .id,
            windows[2].id
        );
        assert!(ProcessIdentity {
            comm: "aNtIgRaViTy\n".into(),
            ..Default::default()
        }
        .matches(gravity.identities));
    }

    #[test]
    fn disambiguates_desktop_by_task_project_preference_then_stacking() {
        let mut windows: Vec<_> = [
            "0x1001 0 111 host Review this request",
            "0x1002 0 111 host Other workspace MoPet",
            "0x1003 0 111 host My alternate window",
        ]
        .into_iter()
        .filter_map(parse_window)
        .collect();
        for window in &mut windows {
            window.class = "antigravity.Antigravity".into();
        }
        let client = linux_launch::client(Some("antigravity")).unwrap();
        let find = |hint: &WindowHint| {
            match_desktop(
                &windows,
                hint,
                &client,
                &HashMap::new(),
                &[0x1003, 0x1002, 0x1001],
            )
            .unwrap()
            .id
            .as_str()
        };
        let mut hint = WindowHint {
            title: Some("Review this request".into()),
            project_name: Some("mopet".into()),
            terminal_match: Some("alternate".into()),
            ..Default::default()
        };
        assert_eq!(find(&hint), "0x1001");
        hint.title = Some("Absent task".into());
        assert_eq!(find(&hint), "0x1002");
        hint.project_name = None;
        assert_eq!(find(&hint), "0x1003");
        hint.terminal_match = None;
        assert_eq!(find(&hint), "0x1001");
    }

    #[test]
    fn prefers_parent_window_and_disambiguates_terminal_title() {
        let windows: Vec<_> = [
            "0x02000001 0 1234 host Terminal other",
            "0x02000002 0 1234 host Terminal MoPet",
            "0x02000003 0 9876 host Terminal MoPet",
        ]
        .into_iter()
        .filter_map(parse_window)
        .collect();
        let hint = WindowHint {
            pid: Some(7777),
            workspace_path: Some("/tmp/MoPet".into()),
            ..Default::default()
        };
        assert_eq!(
            match_window(&windows, &hint, &[7777, 1234]).unwrap().id,
            "0x02000002"
        );
    }

    #[test]
    fn selects_exact_title_and_pid_then_reports_ambiguous_match() {
        let windows: Vec<_> = [
            "0x02000001  0 1234 host R001 Terminal",
            "0x02000002  0 1234 host R001 Terminal project",
            "0x02000003  0 5678 host Other Terminal",
        ]
        .into_iter()
        .filter_map(parse_window)
        .collect();
        let hint = WindowHint {
            pid: Some(1234),
            title: Some("r001 terminal".into()),
            ..Default::default()
        };
        assert_eq!(
            match_window(&windows, &hint, &[7727, 1234]).unwrap().id,
            "0x02000001"
        );
        assert!(match_window(
            &windows,
            &WindowHint {
                title: Some("Terminal".into()),
                ..Default::default()
            },
            &[]
        )
        .is_err());
        assert!(match_window(
            &windows,
            &WindowHint {
                pid: Some(4321),
                ..Default::default()
            },
            &[]
        )
        .is_err());
        assert!(match_window(&windows, &WindowHint::default(), &[]).is_err());
    }

    #[test]
    fn keeps_verified_terminal_with_generic_title_and_only_uses_terminal_classes_for_project_fallback() {
        let mut windows: Vec<_> = [
            "0x1001 0 1234 host vincent@lab: ~/work",
            "0x1002 0 9876 host MoPet Project — Firefox",
        ].into_iter().filter_map(parse_window).collect();
        let hint = WindowHint {
            title: Some("Codex".into()),
            workspace_path: Some("/tmp/MoPet Project".into()),
            ..Default::default()
        };
        assert_eq!(match_window(&windows, &hint, &[4321, 1234]).unwrap().id, "0x1001");
        assert!(match_window(&windows, &hint, &[]).is_err());
        windows[0].title = "Terminal — MoPet Project".into();
        windows[0].class = "gnome-terminal.Gnome-terminal".into();
        assert_eq!(match_window(&windows, &hint, &[]).unwrap().id, "0x1001");
    }
}
