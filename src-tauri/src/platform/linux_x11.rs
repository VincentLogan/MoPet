use std::{
    process::{Command, Output},
    thread,
    time::Duration,
};

use super::{FocusResult, PlatformOps, WindowHint};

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

fn match_window<'a>(windows: &'a [Window], hint: &WindowHint) -> Result<&'a Window, String> {
    let title = hint
        .title
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty());
    if hint.pid.is_none() && title.is_none() {
        return Err("此任务尚未绑定窗口。可在模拟任务中填写窗口标题或 PID。".into());
    }
    let eligible = windows.iter().filter(|window| {
        window.pid != std::process::id() && hint.pid.is_none_or(|pid| window.pid == pid)
    });
    let mut matches: Vec<_> = eligible
        .filter(|window| {
            title.is_none_or(|title| window.title.to_lowercase().contains(&title.to_lowercase()))
        })
        .collect();
    if matches.len() > 1 {
        if let Some(title) = title {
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
        [] => Err("找不到绑定的 X11 窗口。请核对窗口标题或 PID。".into()),
        _ => Err("匹配到多个 X11 窗口，请补充 PID 或更具体的标题。".into()),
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
        let target = match match_window(&windows, hint) {
            Ok(window) => window,
            Err(error) => return FocusResult::unavailable(error),
        };
        if let Err(error) = command("wmctrl", &["-ia", &target.id]) {
            return FocusResult::unavailable(error);
        }
        for _ in 0..10 {
            if active_window().as_deref().and_then(xid) == xid(&target.id) {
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
        assert_eq!(match_window(&windows, &hint).unwrap().id, "0x02000001");
        assert!(match_window(
            &windows,
            &WindowHint {
                title: Some("Terminal".into()),
                ..Default::default()
            }
        )
        .is_err());
        assert!(match_window(
            &windows,
            &WindowHint {
                pid: Some(4321),
                ..Default::default()
            }
        )
        .is_err());
        assert!(match_window(&windows, &WindowHint::default()).is_err());
    }
}
