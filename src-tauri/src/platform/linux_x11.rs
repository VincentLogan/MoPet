use std::{
    path::Path,
    process::{Command, Output, Stdio},
    thread,
    time::Duration,
};

use super::{
    process::{self, Mux},
    FocusResult, PlatformOps, WindowHint,
};

pub struct LinuxX11;

struct Window {
    id: String,
    pid: u32,
    title: String,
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
    fields.next()?;
    let pid = fields.next()?.parse().ok()?;
    fields.next()?;
    Some(Window {
        id,
        pid,
        title: fields.collect::<Vec<_>>().join(" "),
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
    let project = normalize(workspace.or(hint.project_name.as_deref()))
        .filter(|name| !matches!(name.as_str(), "antigravity" | "codex"));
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
        if title.is_none() && preferred.is_none() {
            return Err(MatchError::Missing);
        }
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
    } else if let Some(title) = &title {
        matches.retain(|window| window.title.to_lowercase().contains(title));
    } else if !has_host {
        return Err(MatchError::Missing);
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

fn launch(hint: &WindowHint) -> FocusResult {
    let Some(line) = hint
        .launch_command
        .as_deref()
        .filter(|line| !line.trim().is_empty())
    else {
        return FocusResult::unavailable("找不到对应的 X11 窗口。可在控制台补充窗口标题关键字。");
    };
    match Command::new("sh")
        .args(["-c", line])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(mut child) => {
            thread::spawn(move || {
                let _ = child.wait();
            });
            FocusResult::unavailable("已发起配置的启动命令。窗口出现后可再次点击任务卡。")
        }
        Err(error) => FocusResult::unavailable(format!("启动命令无法运行（{error}）")),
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

impl PlatformOps for LinuxX11 {
    fn focus_window(&self, hint: &WindowHint) -> FocusResult {
        let windows = match command("wmctrl", &["-lp"]) {
            Ok(output) => String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter_map(parse_window)
                .collect::<Vec<_>>(),
            Err(error) => return FocusResult::unavailable(error),
        };
        let ancestry = hint.pid.map(process::ancestors).unwrap_or_default();
        let mux = hint.pid.and_then(process::mux);
        let mut matched = match_window(&windows, hint, &ancestry);
        if let Some(Mux::Tmux { socket, pane }) = &mux {
            let chains = tmux_clients(socket, pane)
                .into_iter()
                .map(process::ancestors);
            let mut clients: Vec<_> = chains
                .filter_map(|chain| match_window(&windows, hint, &chain).ok())
                .collect();
            clients.sort_by(|a, b| a.id.cmp(&b.id));
            clients.dedup_by(|a, b| a.id == b.id);
            matched = match clients.as_slice() {
                [window] => Ok(window),
                [] => matched,
                _ => Err(MatchError::Ambiguous),
            };
        }
        let target = match matched {
            Ok(window) => window,
            Err(MatchError::Missing) => return launch(hint),
            Err(MatchError::Ambiguous) => {
                return FocusResult::unavailable(
                    "匹配到多个 X11 窗口。请补充项目名或更具体的窗口标题关键字。",
                )
            }
        };
        if let Err(error) = command("wmctrl", &["-ia", &target.id]) {
            return FocusResult::unavailable(error);
        }
        for _ in 0..10 {
            if active_window().as_deref().and_then(xid) == xid(&target.id) {
                if let Some(mux) = &mux {
                    focus_mux(mux);
                }
                return FocusResult {
                    focused: true,
                    message: "已切换到目标窗口".into(),
                };
            }
            thread::sleep(Duration::from_millis(30));
        }
        FocusResult::unavailable("窗口管理器未将目标窗口切到前台。")
    }

    fn fullscreen_active(&self) -> bool {
        active_window()
            .and_then(|id| command("xprop", &["-id", &id, "_NET_WM_STATE"]).ok())
            .is_some_and(|output| {
                String::from_utf8_lossy(&output.stdout).contains("_NET_WM_STATE_FULLSCREEN")
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
