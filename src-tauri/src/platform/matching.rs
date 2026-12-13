use std::collections::HashMap;

use super::WindowHint;

pub struct Window {
    pub id: String,
    pub pid: u32,
    pub title: String,
    pub class: String,
}

#[derive(Default)]
pub struct ProcessIdentity {
    pub comm: String,
    pub executable: String,
}

impl ProcessIdentity {
    pub fn matches(&self, identities: &[&str]) -> bool {
        identity_matches(&self.comm, identities) || identity_matches(&self.executable, identities)
    }
}

fn workspace_name(path: &str) -> Option<&str> {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
}

pub struct ClientIdentity {
    pub name: &'static str,
    pub identities: &'static [&'static str],
}

pub fn client_identity(agent_id: Option<&str>) -> Option<ClientIdentity> {
    Some(match agent_id? {
        "antigravity" => ClientIdentity {
            name: "Antigravity",
            identities: &["antigravity"],
        },
        "codex" => ClientIdentity {
            name: "Codex（ChatGPT）",
            identities: &["codex", "chatgpt"],
        },
        "claude" => ClientIdentity {
            name: "Claude Code",
            identities: &["claude", "claudedesktop", "claudecode"],
        },
        "deepseek" => ClientIdentity {
            name: "DeepSeek Harness",
            identities: &[
                "deepseek",
                "deepseek-harness",
                "deepseekharness",
                "dsh",
                "dshdesktop",
            ],
        },
        _ => return None,
    })
}

pub fn identity_matches(value: &str, identities: &[&str]) -> bool {
    value
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .any(|word| identities.iter().any(|id| word.eq_ignore_ascii_case(id)))
}

pub const BROWSERS: &[&str] = &[
    "chrome",
    "chromium",
    "firefox",
    "firefoxdeveloperedition",
    "brave",
    "edge",
    "msedge",
    "msedgewebview2",
    "opera",
    "vivaldi",
    "librewolf",
    "waterfox",
    "zen",
    "crx",
];
pub const TERMINALS: &[&str] = &[
    "terminal",
    "kitty",
    "alacritty",
    "konsole",
    "xterm",
    "wezterm",
    "tilix",
    "ptyxis",
    "ghostty",
    "terminator",
    "eterm",
    "rxvt",
    "yakuake",
    "guake",
];

pub fn match_desktop<'a>(
    windows: &'a [Window],
    hint: &WindowHint,
    client: &ClientIdentity,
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
    let project = hint.workspace_path.as_deref().and_then(workspace_name);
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
        window_id(&window.id).and_then(|id| stacking.iter().position(|&value| value == id))
    })
}

#[cfg(any(target_os = "windows", test))]
pub fn windows_window_class(class: &str, process: &ProcessIdentity) -> Option<String> {
    // Chrome and Electron share this toolkit class. The executable identifies the app.
    let chromium_widget = class.starts_with("Chrome_WidgetWin_");
    if process.matches(BROWSERS)
        || (chromium_widget && process.executable.is_empty())
        || (!chromium_widget && identity_matches(class, BROWSERS))
    {
        return None;
    }
    if chromium_widget || class.is_empty() {
        return Some(process.executable.clone());
    }
    Some(format!("{class} {}", process.executable))
}

#[derive(Debug, PartialEq, Eq)]
pub enum MatchError {
    Missing,
    Ambiguous,
}

pub fn match_window<'a>(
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
    let workspace = hint.workspace_path.as_deref().and_then(workspace_name);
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
                title
                    .as_ref()
                    .is_some_and(|title| window.title.to_lowercase().contains(title))
            })
            .collect();
        if !title_matches.is_empty() {
            matches = title_matches;
        } else if !has_host {
            let Some(project) = &project else {
                return Err(MatchError::Missing);
            };
            matches.retain(|window| {
                terminal_class(&window.class) && window.title.to_lowercase().contains(project)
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

fn terminal_class(class: &str) -> bool {
    const WINDOWS: &[&str] = &[
        "windowsterminal",
        "openconsole",
        "conhost",
        "pwsh",
        "powershell",
        "cmd",
        "mintty",
        "code",
        "wezterm-gui",
    ];
    const MACOS: &[&str] = &["iterm", "iterm2", "warp", "hyper", "code", "cursor"];
    identity_matches(class, TERMINALS)
        || (cfg!(windows) && identity_matches(class, WINDOWS))
        || (cfg!(target_os = "macos") && identity_matches(class, MACOS))
}

pub fn window_id(id: &str) -> Option<u64> {
    u64::from_str_radix(id.strip_prefix("0x")?, 16).ok()
}

pub fn codex_thread_uri(id: &str) -> Option<String> {
    let valid = id.len() == 36
        && id.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        });
    valid.then(|| format!("codex://threads/{id}"))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_electron_apps_without_matching_browser_windows() {
        let app = |executable: &str| ProcessIdentity {
            executable: executable.into(),
            ..Default::default()
        };
        let class = "Chrome_WidgetWin_1";
        assert_eq!(
            windows_window_class(class, &app("Antigravity.exe")).as_deref(),
            Some("Antigravity.exe")
        );
        assert_eq!(windows_window_class(class, &app("chrome.exe")), None);
        assert_eq!(windows_window_class(class, &app("msedge.exe")), None);
        assert_eq!(windows_window_class(class, &app("")), None);
        assert!(
            windows_window_class("CASCADIA_HOSTING_WINDOW_CLASS", &app("WindowsTerminal.exe"))
                .unwrap()
                .contains("WindowsTerminal.exe")
        );
    }
}
