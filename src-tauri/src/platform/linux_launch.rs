use std::{
    env, fs, io,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

use super::{FocusResult, WindowHint};

pub struct Client {
    pub name: &'static str,
    pub identities: &'static [&'static str],
    executables: &'static [&'static str],
    desktop_entries: &'static [&'static str],
    install_paths: &'static [&'static str],
}

pub fn client(agent_id: Option<&str>) -> Option<Client> {
    Some(match agent_id? {
        "antigravity" => Client {
            name: "Antigravity",
            identities: &["antigravity"],
            executables: &["antigravity"],
            desktop_entries: &["antigravity.desktop", "com.google.antigravity.desktop"],
            install_paths: &[
                "~/.local/opt/antigravity/current/antigravity",
                "/opt/antigravity/antigravity",
            ],
        },
        "codex" => Client {
            name: "Codex（ChatGPT）",
            identities: &["codex", "chatgpt"],
            executables: &["codex-desktop", "chatgpt-desktop", "chatgpt", "ChatGPT"],
            desktop_entries: &[
                "codex-desktop.desktop",
                "chatgpt.desktop",
                "ChatGPT.desktop",
                "com.openai.codex.desktop",
                "com.openai.ChatGPT.desktop",
            ],
            install_paths: &["/usr/lib/chatgpt/ChatGPT", "/opt/ChatGPT/ChatGPT"],
        },
        "claude" => Client {
            name: "Claude Code",
            identities: &["claude", "claudedesktop", "claudecode"],
            executables: &["claude-desktop", "anthropic-claude", "Claude"],
            desktop_entries: &[
                "claude-desktop.desktop",
                "claude.desktop",
                "com.anthropic.Claude.desktop",
                "com.anthropic.claude.desktop",
            ],
            install_paths: &["/opt/Claude/Claude", "/usr/lib/claude-desktop/claude"],
        },
        "deepseek" => Client {
            name: "DeepSeek Harness",
            identities: &[
                "deepseek",
                "deepseek-harness",
                "deepseekharness",
                "dsh",
                "dshdesktop",
            ],
            executables: &[
                "dsh-desktop",
                "deepseek-harness",
                "deepseek-desktop",
                "DeepSeek",
            ],
            desktop_entries: &[
                "deepseek-harness.desktop",
                "dsh-desktop.desktop",
                "deepseek-desktop.desktop",
                "deepseek.desktop",
            ],
            install_paths: &["/opt/DeepSeek/DeepSeek", "/opt/DeepSeek Harness/DeepSeek"],
        },
        _ => return None,
    })
}

#[derive(Debug, PartialEq, Eq)]
enum Entry {
    Configured(String),
    Executable(PathBuf),
    Desktop(PathBuf),
}

fn executable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

fn entries(
    hint: &WindowHint,
    client: Option<&Client>,
    path_dirs: &[PathBuf],
    desktop_dirs: &[PathBuf],
    home: Option<&Path>,
) -> Vec<Entry> {
    if let Some(line) = hint
        .launch_command
        .as_deref()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        return vec![Entry::Configured(line.into())];
    }
    // A desktop app cannot reopen a terminal conversation or reproduce its mux environment.
    let Some(client) = client.filter(|_| !hint.cli) else {
        return vec![];
    };
    let mut found = Vec::new();
    for name in client.executables {
        if let Some(path) = path_dirs
            .iter()
            .map(|dir| dir.join(name))
            .find(|path| executable(path))
        {
            found.push(Entry::Executable(path));
        }
    }
    for dir in desktop_dirs {
        found.extend(
            client
                .desktop_entries
                .iter()
                .map(|name| dir.join(name))
                .filter(|path| path.is_file())
                .map(Entry::Desktop),
        );
    }
    found.extend(
        client
            .install_paths
            .iter()
            .filter_map(|path| {
                if let Some(relative) = path.strip_prefix("~/") {
                    Some(home?.join(relative))
                } else {
                    Some(PathBuf::from(path))
                }
            })
            .filter(|path| executable(path))
            .map(Entry::Executable),
    );
    if hint.agent_id.as_deref() == Some("antigravity") {
        let mut versions: Vec<_> = home
            .into_iter()
            .flat_map(|home| {
                fs::read_dir(home.join(".local/opt/antigravity"))
                    .into_iter()
                    .flatten()
            })
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| entry.path().join("antigravity"))
            .filter(|path| executable(path))
            .collect();
        versions.sort_unstable_by(|left, right| right.cmp(left));
        found.extend(versions.into_iter().map(Entry::Executable));
    }
    found
}

fn detached(command: &mut Command) -> io::Result<()> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // A quick shell or executable failure should not appear as a successful launch.
    thread::sleep(Duration::from_millis(30));
    if let Some(status) = child.try_wait()? {
        return if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!("启动入口提前退出（{status}）")))
        };
    }
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub fn launch(hint: &WindowHint, client: Option<&Client>) -> FocusResult {
    let home = env::var_os("HOME").map(PathBuf::from);
    let path_dirs =
        env::var_os("PATH").map_or_else(Vec::new, |path| env::split_paths(&path).collect());
    let user_data = env::var_os("XDG_DATA_HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|dir| dir.join(".local/share")));
    let system_data = env::var_os("XDG_DATA_DIRS")
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let desktop_dirs: Vec<_> = user_data
        .into_iter()
        .chain(env::split_paths(&system_data))
        .map(|dir| dir.join("applications"))
        .collect();
    let mut last_error = None;
    for entry in entries(hint, client, &path_dirs, &desktop_dirs, home.as_deref()) {
        let result = match &entry {
            Entry::Configured(line) => detached(Command::new("sh").args(["-c", line])),
            Entry::Executable(path) => detached(&mut Command::new(path)),
            // GIO handles desktop-entry arguments and field codes without handing Exec to a shell.
            Entry::Desktop(path) => Command::new("gio")
                .arg("launch")
                .arg(path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .and_then(|status| {
                    if status.success() {
                        Ok(())
                    } else {
                        Err(io::Error::other("桌面启动入口返回错误"))
                    }
                }),
        };
        match result {
            Ok(()) => {
                return FocusResult {
                    focused: false,
                    launched: true,
                    message: format!(
                        "正在启动 {}…",
                        client.map_or("配置的客户端", |client| client.name)
                    ),
                }
            }
            Err(error) => last_error = Some(error),
        }
    }
    if let Some(error) = last_error {
        return FocusResult::unavailable(format!("无法启动客户端（{error}）"));
    }
    if let Some(client) = client.filter(|_| !hint.cli) {
        FocusResult::unavailable(format!(
            "找不到 {} 的窗口或启动入口。可在控制台设置启动命令。",
            client.name
        ))
    } else {
        FocusResult::unavailable("找不到对应的 X11 窗口。可在控制台补充窗口标题关键字。")
    }
}

fn codex_thread_uri(id: &str) -> Option<String> {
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

pub fn open_codex_thread(id: &str) -> Option<FocusResult> {
    let uri = codex_thread_uri(id)?;
    Command::new("gio")
        .args(["open", &uri])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()?
        .success()
        .then(|| FocusResult {
            focused: false,
            launched: true,
            message: "已请求打开 Codex 对话。".into(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_links_accept_only_local_thread_ids() {
        let id = "01234567-89ab-cdef-0123-456789abcdef";
        assert_eq!(codex_thread_uri(id), Some(format!("codex://threads/{id}")));
        assert_eq!(codex_thread_uri("new"), None);
        assert_eq!(codex_thread_uri("01234567-89ab-cdef-0123-456789abcdef?x"), None);
    }

    #[test]
    fn recognizes_claude_and_dsh_desktop_launchers_without_using_the_bare_cli() {
        let root = env::temp_dir().join(format!("mopet-r005-launchers-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        for name in ["claude", "dsh", "dsh-desktop"] {
            let path = root.join(name);
            fs::write(&path, "#!/bin/sh\nexit 0\n").unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let dirs = std::slice::from_ref(&root);
        for (id, name, expected) in [
            ("claude", "com.anthropic.claude.desktop", None),
            ("deepseek", "deepseek-harness.desktop", Some("dsh-desktop")),
        ] {
            fs::write(root.join(name), "[Desktop Entry]\nName=Fixture\n").unwrap();
            let hint = WindowHint {
                agent_id: Some(id.into()),
                ..Default::default()
            };
            let app = client(Some(id)).unwrap();
            let found = entries(&hint, Some(&app), dirs, dirs, None);
            let mut expected_entries = Vec::new();
            if let Some(exe) = expected {
                expected_entries.push(Entry::Executable(root.join(exe)));
            }
            expected_entries.push(Entry::Desktop(root.join(name)));
            assert_eq!(&found[..expected_entries.len()], expected_entries);
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn configured_command_that_immediately_fails_is_reported() {
        assert!(detached(Command::new("sh").args(["-c", "exit 7"])).is_err());
        assert!(detached(Command::new("sh").args(["-c", "exit 0"])).is_ok());
    }

    #[test]
    fn prefers_configured_launch_then_path_desktop_and_installations() {
        let root = env::temp_dir().join(format!("mopet-launch-test-{}", std::process::id()));
        let path = root.join("bin");
        let desktop = root.join("applications");
        let install = root.join(".local/opt/antigravity/2.35.2");
        let mut hint = WindowHint {
            agent_id: Some("antigravity".into()),
            ..Default::default()
        };
        let app = client(hint.agent_id.as_deref()).unwrap();
        for dir in [&path, &desktop, &install] {
            fs::create_dir_all(dir).unwrap();
        }
        for binary in [path.join("antigravity"), install.join("antigravity")] {
            fs::write(&binary, "#!/bin/sh\nexit 0\n").unwrap();
            fs::set_permissions(binary, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(
            desktop.join("antigravity.desktop"),
            "[Desktop Entry]\nName=Antigravity\n",
        )
        .unwrap();
        let discover = |hint: &WindowHint| {
            entries(
                hint,
                Some(&app),
                std::slice::from_ref(&path),
                std::slice::from_ref(&desktop),
                Some(&root),
            )
        };
        let found = discover(&hint);
        assert_eq!(found[0], Entry::Executable(path.join("antigravity")));
        assert_eq!(
            found[1],
            Entry::Desktop(desktop.join("antigravity.desktop"))
        );
        assert_eq!(
            found.last(),
            Some(&Entry::Executable(install.join("antigravity")))
        );
        hint.cli = true;
        assert!(discover(&hint).is_empty());
        hint.launch_command = Some(" custom-client --work ".into());
        assert_eq!(
            discover(&hint),
            [Entry::Configured("custom-client --work".into())]
        );
        fs::remove_dir_all(root).unwrap();
    }
}
