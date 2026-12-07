use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use crate::state::{Task, TaskState};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mux {
    Tmux { socket: String, pane: String },
    Kitty { socket: String, window: u64 },
}

pub fn alive(pid: u32) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|stat| stat_tail(&stat).map(|(state, _)| state != "Z"))
        .unwrap_or(false)
}

fn stat_tail(stat: &str) -> Option<(&str, u32)> {
    let mut fields = stat.rsplit_once(')')?.1.split_whitespace();
    Some((fields.next()?, fields.next()?.parse().ok()?))
}

pub fn ancestors(pid: u32) -> Vec<u32> {
    parents(pid, |current| {
        let stat = fs::read_to_string(format!("/proc/{current}/stat")).ok()?;
        stat_tail(&stat).map(|(_, parent)| parent)
    })
}

fn parents(mut pid: u32, parent: impl Fn(u32) -> Option<u32>) -> Vec<u32> {
    let mut result = Vec::new();
    while pid > 1 && result.len() < 64 && !result.contains(&pid) {
        result.push(pid);
        let Some(next) = parent(pid) else { break };
        pid = next;
    }
    result
}

pub fn mux(pid: u32) -> Option<Mux> {
    let bytes = fs::read(format!("/proc/{pid}/environ")).ok()?;
    mux_from_environ(&bytes)
}

pub fn terminal_window_id(pid: u32) -> Option<u64> {
    let bytes = fs::read(format!("/proc/{pid}/environ")).ok()?;
    parse_terminal_window_id(environment_value(&bytes, b"WINDOWID=")?)
}

fn parse_terminal_window_id(value: &str) -> Option<u64> {
    let number = if let Some(hex) = value.strip_prefix("0x") {
        u32::from_str_radix(hex, 16).ok()?
    } else {
        value.parse::<u32>().ok()?
    };
    (number != 0).then_some(u64::from(number))
}

fn environment_value<'a>(bytes: &'a [u8], key: &[u8]) -> Option<&'a str> {
    bytes
        .split(|&byte| byte == 0)
        .find_map(|entry| std::str::from_utf8(entry.strip_prefix(key)?).ok())
}

fn mux_from_environ(bytes: &[u8]) -> Option<Mux> {
    // Retain only terminal routing fields; never copy environment contents into a snapshot.
    let value = |key: &[u8]| environment_value(bytes, key);
    if let Some((tmux, pane)) = value(b"TMUX=").zip(value(b"TMUX_PANE=")) {
        let socket = tmux.split(',').next()?;
        if socket.starts_with('/')
            && pane
                .strip_prefix('%')
                .is_some_and(|n| n.parse::<u64>().is_ok())
        {
            return Some(Mux::Tmux {
                socket: socket.into(),
                pane: pane.into(),
            });
        }
    }
    let socket = value(b"KITTY_LISTEN_ON=")?.strip_prefix("unix:")?;
    let window = value(b"KITTY_WINDOW_ID=")?.parse().ok()?;
    (socket.starts_with('/') || socket.starts_with('@')).then(|| Mux::Kitty {
        socket: format!("unix:{socket}"),
        window,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum CliAgent {
    Antigravity,
    Codex,
    Claude,
    DeepSeek,
}

impl CliAgent {
    fn from_id(id: &str) -> Option<Self> {
        match id {
            "antigravity" => Some(Self::Antigravity),
            "codex" => Some(Self::Codex),
            "claude" => Some(Self::Claude),
            "deepseek" => Some(Self::DeepSeek),
            _ => None,
        }
    }

    fn executable(name: &str) -> Option<Self> {
        match name {
            "agy" | "antigravity-cli" | "antigravity-cl" => Some(Self::Antigravity),
            "claude" | "claude-code" => Some(Self::Claude),
            "dsh" | "deepseek" | "deepseek-harness" | "deepseek-harnes" => Some(Self::DeepSeek),
            "codex-desktop" | "codex-app-server" => None,
            name if name == "codex" || name.starts_with("codex-") => Some(Self::Codex),
            _ => None,
        }
    }
}

fn basename(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
}

fn wrapper(name: &str) -> bool {
    matches!(name, "node" | "nodejs" | "bun" | "mainthread")
}

fn cli_agent(comm: &str, bytes: &[u8]) -> Option<CliAgent> {
    let mut args = bytes
        .split(|&byte| byte == 0)
        .filter_map(|word| std::str::from_utf8(word).ok());
    let executable = basename(args.next()?).to_ascii_lowercase();
    let args: Vec<_> = args.filter(|arg| !arg.is_empty()).collect();
    if args
        .iter()
        .any(|arg| arg.starts_with("--type=") || matches!(*arg, "app-server" | "--desktop"))
    {
        return None;
    }
    if executable.contains("desktop") || comm.contains("desktop") {
        return None;
    }
    if wrapper(&executable) {
        // Only the script entry point can identify a wrapper. User arguments
        // may themselves name any of the clients or contain transcript text.
        let script = args
            .iter()
            .find(|arg| !arg.starts_with('-') && **arg != "run")?;
        if args
            .iter()
            .take_while(|arg| *arg != script)
            .any(|arg| matches!(*arg, "-e" | "--eval" | "-p" | "--print"))
        {
            return None;
        }
        let agent = match basename(script)
            .strip_suffix(".js")
            .unwrap_or_else(|| basename(script))
        {
            "agy" | "antigravity-cli" => CliAgent::Antigravity,
            "codex" => CliAgent::Codex,
            "claude" | "claude-code" => CliAgent::Claude,
            "dsh" | "deepseek-harness" | "deepseek" => CliAgent::DeepSeek,
            _ if script.contains("/@anthropic-ai/claude-code/") => CliAgent::Claude,
            _ if script.contains("/@deepseek-ai/dsh/")
                || script.contains("/@deepseek-ai/deepseek-harness/") =>
            {
                CliAgent::DeepSeek
            }
            _ => return None,
        };
        if agent == CliAgent::DeepSeek
            && args.iter().skip_while(|arg| *arg != script).nth(1) == Some(&"web")
        {
            return None;
        }
        return Some(agent);
    }
    let agent = CliAgent::executable(&executable).or_else(|| CliAgent::executable(comm))?;
    if agent == CliAgent::DeepSeek && args.first() == Some(&"web") {
        return None;
    }
    Some(agent)
}

struct Candidate {
    pid: u32,
    agent: CliAgent,
    cwd: Option<PathBuf>,
    files: HashSet<PathBuf>,
}

fn find_candidate(entry: fs::DirEntry, agents: &HashSet<CliAgent>) -> Option<Candidate> {
    let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
    let proc = entry.path();
    let comm = fs::read_to_string(proc.join("comm"))
        .ok()?
        .trim()
        .to_ascii_lowercase();
    if !wrapper(&comm) && !CliAgent::executable(&comm).is_some_and(|agent| agents.contains(&agent))
    {
        return None;
    }
    let agent = cli_agent(&comm, &fs::read(proc.join("cmdline")).ok()?)?;
    if !agents.contains(&agent) || !alive(pid) {
        return None;
    }
    let files = fs::read_dir(proc.join("fd"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|fd| fs::read_link(fd.path()).ok())
        .filter(|file| {
            file.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".jsonl") || name.ends_with(".jsonl.zstd"))
        })
        .collect();
    Some(Candidate {
        pid,
        agent,
        cwd: fs::read_link(proc.join("cwd")).ok(),
        files,
    })
}

fn can_bind(task: &Task) -> bool {
    task.source == "cli"
        || task
            .window_hint
            .as_ref()
            .is_some_and(|hint| hint.detect_cli)
}

pub fn bind_cli(tasks: &mut [(PathBuf, Task)]) {
    let agents: HashSet<_> = tasks
        .iter()
        .filter(|(_, task)| can_bind(task))
        .filter_map(|(_, task)| CliAgent::from_id(&task.agent_id))
        .collect();
    if agents.is_empty() {
        return;
    }
    let mut candidates: Vec<_> = fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| find_candidate(entry, &agents))
        .collect();
    if candidates.is_empty() {
        return;
    }
    // A launcher such as npm's Codex script and its native child are one CLI session.
    // Keep any parent that holds its own transcript, but avoid counting wrappers twice.
    let parents: HashSet<_> = candidates
        .iter()
        .flat_map(|candidate| {
            let agent = candidate.agent;
            ancestors(candidate.pid)
                .into_iter()
                .skip(1)
                .map(move |pid| (agent, pid))
        })
        .collect();
    candidates.retain(|candidate| {
        !candidate.files.is_empty() || !parents.contains(&(candidate.agent, candidate.pid))
    });

    for (index, pid) in bindings(tasks, &candidates) {
        set_pid(&mut tasks[index].1, pid);
    }
}

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn bindings(tasks: &[(PathBuf, Task)], candidates: &[Candidate]) -> Vec<(usize, u32)> {
    let mut exact: HashMap<_, Vec<_>> = HashMap::new();
    let mut directories: HashMap<_, Vec<_>> = HashMap::new();
    for candidate in candidates {
        for file in &candidate.files {
            exact
                .entry((candidate.agent, file.as_path()))
                .or_default()
                .push(candidate.pid);
        }
        if let Some(cwd) = &candidate.cwd {
            directories
                .entry((candidate.agent, cwd.as_path()))
                .or_default()
                .push(candidate.pid);
        }
    }

    let mut links = Vec::new();
    let mut bound = HashSet::new();
    let mut fallback: HashMap<_, Vec<_>> = HashMap::new();
    let mut agy_without_workspace = Vec::new();
    for (index, (file, task)) in tasks
        .iter()
        .enumerate()
        .filter(|(_, (_, task))| can_bind(task))
    {
        let Some(agent) = CliAgent::from_id(&task.agent_id) else {
            continue;
        };
        let path = canonical(file);
        if let Some(pids) = exact.get(&(agent, path.as_path())) {
            if let [pid] = pids.as_slice() {
                links.push((index, *pid));
            }
            // Uncertain owners of an exact FD cannot be borrowed for CWD fallback.
            bound.extend(pids.iter().copied());
        } else if task.state != TaskState::Grin {
            if let Some(cwd) = task
                .window_hint
                .as_ref()
                .filter(|hint| hint.pid.is_none())
                .and_then(|hint| hint.workspace_path.as_deref())
            {
                fallback
                    .entry((agent, canonical(Path::new(cwd))))
                    .or_default()
                    .push((index, task.updated_at));
            } else if agent == CliAgent::Antigravity {
                agy_without_workspace.push(index);
            }
        }
    }
    for ((agent, cwd), mut sessions) in fallback {
        sessions.sort_unstable_by_key(|&(_, time)| std::cmp::Reverse(time));
        let index = match sessions.as_slice() {
            [(index, _)] => *index,
            [(index, first), (_, second), ..] if agent == CliAgent::Codex && first > second => {
                *index
            }
            _ => continue,
        };
        let mut pids = directories
            .get(&(agent, cwd.as_path()))
            .into_iter()
            .flatten()
            .filter(|pid| !bound.contains(pid));
        if let (Some(pid), None) = (pids.next(), pids.next()) {
            links.push((index, *pid));
            bound.insert(*pid);
        }
    }
    // agy transcripts may omit cwd. Bind only a single unmatched round and terminal process.
    if let [index] = agy_without_workspace.as_slice() {
        let mut processes = candidates.iter().filter(|candidate| {
            candidate.agent == CliAgent::Antigravity && !bound.contains(&candidate.pid)
        });
        if let (Some(candidate), None) = (processes.next(), processes.next()) {
            links.push((*index, candidate.pid));
        }
    }
    links
}

fn set_pid(task: &mut Task, pid: u32) {
    let Some(hint) = task.window_hint.as_mut() else {
        return;
    };
    hint.pid = Some(pid);
    if task.agent_id == "antigravity" && hint.workspace_path.is_none() {
        if let Ok(cwd) = fs::read_link(format!("/proc/{pid}/cwd")) {
            if task.project_name == "Antigravity" {
                if let Some(name) = cwd.file_name().and_then(|name| name.to_str()) {
                    task.project_name = name.into();
                }
            }
            hint.workspace_path = cwd.to_str().map(str::to_owned);
        }
    }
    if hint.detect_cli && task.source != "cli" {
        task.source = "cli".into();
    }
    hint.terminal_mux = mux(pid).map(|target| match target {
        Mux::Tmux { pane, .. } => format!("tmux:{pane}"),
        Mux::Kitty { window, .. } => format!("kitty:{window}"),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_native_and_wrapped_cli_processes_without_matching_prompt_arguments() {
        assert_eq!(
            cli_agent("claude", b"/home/user/.local/bin/claude\0--resume\0"),
            Some(CliAgent::Claude)
        );
        assert_eq!(
            cli_agent(
                "mainthread",
                b"node\0--enable-source-maps\0/tmp/node_modules/@anthropic-ai/claude-code/cli.js\0"
            ),
            Some(CliAgent::Claude)
        );
        assert_eq!(
            cli_agent(
                "bun",
                b"bun\0run\0/tmp/node_modules/@deepseek-ai/dsh/dist/index.js\0"
            ),
            Some(CliAgent::DeepSeek)
        );
        assert_eq!(
            cli_agent("deepseek-harnes", b"/usr/bin/deepseek-harness\0run\0"),
            Some(CliAgent::DeepSeek)
        );
        assert_eq!(
            cli_agent("codex", b"/usr/bin/codex-x86_64\0exec\0"),
            Some(CliAgent::Codex)
        );
        assert_eq!(
            cli_agent("node", b"node\0/opt/codex/bin/codex.js\0"),
            Some(CliAgent::Codex)
        );
        for (comm, argv) in [
            ("claude-desktop", b"/opt/Claude/claude-desktop\0".as_slice()),
            (
                "node",
                b"node\0/other.js\0/tmp/@anthropic-ai/claude-code/cli.js\0".as_slice(),
            ),
            ("dsh", b"dsh\0web\0".as_slice()),
            ("codex", b"codex\0app-server\0".as_slice()),
            ("claude", b"claude\0--type=renderer\0".as_slice()),
        ] {
            assert_eq!(cli_agent(comm, argv), None, "{comm}");
        }
    }

    #[test]
    fn accepts_only_nonzero_x11_window_ids() {
        assert_eq!(parse_terminal_window_id("12345"), Some(12345));
        assert_eq!(parse_terminal_window_id("0x3039"), Some(12345));
        assert_eq!(parse_terminal_window_id("0"), None);
        assert_eq!(parse_terminal_window_id("0x00200001;false"), None);
    }

    #[test]
    fn exact_fds_win_and_cwd_requires_an_unambiguous_candidate_of_the_same_agent() {
        use crate::platform::WindowHint;
        let task = |agent: &str, path: &str, cwd: &str, updated_at| {
            (
                path.into(),
                Task {
                    task_id: path.into(),
                    agent_id: agent.into(),
                    source: "cli".into(),
                    state: TaskState::Work,
                    title: String::new(),
                    project_name: String::new(),
                    started_at: 1,
                    updated_at,
                    duration_sec: 0,
                    context_pct: None,
                    window_hint: Some(WindowHint {
                        workspace_path: Some(cwd.into()),
                        ..Default::default()
                    }),
                },
            )
        };
        let candidate = |agent, pid, cwd: &str, files: &[&str]| Candidate {
            pid,
            agent,
            cwd: Some(cwd.into()),
            files: files.iter().map(PathBuf::from).collect(),
        };
        let mut tasks = [
            task("claude", "/x/claude.jsonl", "/x/work", 1),
            task("deepseek", "/x/session.v4.jsonl.zstd", "/x/work", 2),
            task("claude", "/x/first.jsonl", "/x/ambiguous", 3),
            task("claude", "/x/other.jsonl", "/x/ambiguous", 4),
            task("deepseek", "/x/dsh.jsonl", "/x/other", 5),
            task("deepseek", "/x/claimed.jsonl", "/x/claimed", 6),
            task("deepseek", "/x/unclaimed.jsonl", "/x/claimed", 7),
        ];
        tasks[1].1.source = "desktop".into();
        tasks[1].1.window_hint.as_mut().unwrap().detect_cli = true;
        let candidates = [
            candidate(
                CliAgent::Claude,
                11,
                "/x/work",
                &["/x/claude.jsonl", "/x/session.v4.jsonl.zstd"],
            ),
            candidate(
                CliAgent::DeepSeek,
                22,
                "/x/not-work",
                &["/x/session.v4.jsonl.zstd"],
            ),
            candidate(CliAgent::Claude, 33, "/x/ambiguous", &[]),
            candidate(CliAgent::DeepSeek, 44, "/x/other", &[]),
            candidate(CliAgent::DeepSeek, 55, "/x/claimed", &["/x/claimed.jsonl"]),
            candidate(CliAgent::DeepSeek, 66, "/x/claimed", &["/x/claimed.jsonl"]),
        ];
        let mut links = bindings(&tasks, &candidates);
        links.sort_unstable();
        assert_eq!(links, [(0, 11), (1, 22), (4, 44)]);
        set_pid(&mut tasks[1].1, 22);
        assert_eq!(tasks[1].1.source, "cli");
    }

    #[test]
    fn parses_process_names_with_parens_and_stops_at_cycles() {
        assert_eq!(stat_tail("42 (bash (test)) S 17 0 0"), Some(("S", 17)));
        assert_eq!(
            parents(42, |pid| Some(if pid == 42 { 17 } else { 42 })),
            [42, 17]
        );
    }

    #[test]
    fn multiplexer_environment_accepts_local_targets() {
        assert_eq!(
            mux_from_environ(b"OTHER=ignored\0TMUX=/tmp/tmux/default,71,0\0TMUX_PANE=%4\0"),
            Some(Mux::Tmux {
                socket: "/tmp/tmux/default".into(),
                pane: "%4".into()
            })
        );
        assert!(mux_from_environ(b"KITTY_LISTEN_ON=tcp:other:5000\0KITTY_WINDOW_ID=4\0").is_none());
    }
}
