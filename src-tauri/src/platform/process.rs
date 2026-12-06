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

fn mux_from_environ(bytes: &[u8]) -> Option<Mux> {
    // Retain only terminal routing fields; never copy environment contents into a snapshot.
    let value = |key: &[u8]| {
        bytes
            .split(|&byte| byte == 0)
            .find_map(|entry| std::str::from_utf8(entry.strip_prefix(key)?).ok())
    };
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

pub fn bind_codex(tasks: &mut [(PathBuf, Task)]) {
    let candidates: Vec<_> = fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
            let comm = fs::read_to_string(entry.path().join("comm")).ok()?;
            if comm.trim() != "codex" && !comm.trim().starts_with("codex-") {
                return None;
            }
            if !alive(pid) {
                return None;
            }
            let command = fs::read(entry.path().join("cmdline")).ok()?;
            if command
                .split(|&byte| byte == 0)
                .skip(1)
                .any(|word| word == b"app-server")
            {
                return None;
            }
            Some((pid, entry.path()))
        })
        .collect();
    if candidates.is_empty() {
        return;
    }
    let mut exact: HashMap<PathBuf, Vec<u32>> = HashMap::new();
    let mut directories: HashMap<PathBuf, Vec<u32>> = HashMap::new();
    let mut bound = HashSet::new();
    for (pid, proc) in candidates {
        if let Ok(cwd) = fs::read_link(proc.join("cwd")) {
            directories.entry(cwd).or_default().push(pid);
        }
        for fd in fs::read_dir(proc.join("fd"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let Ok(path) = fs::read_link(fd.path()) else {
                continue;
            };
            if !path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("rollout-") && name.ends_with(".jsonl"))
            {
                continue;
            }
            let pids = exact.entry(path).or_default();
            if !pids.contains(&pid) {
                pids.push(pid);
            }
        }
    }
    for (file, task) in tasks.iter_mut().filter(|(_, task)| task.source == "cli") {
        let canonical = file.canonicalize().unwrap_or_else(|_| file.clone());
        if let Some([pid]) = exact.get(&canonical).map(Vec::as_slice) {
            set_pid(task, *pid);
            bound.insert(*pid);
        }
    }
    // CWD fallback is safe only for one unmatched process and a unique most
    // recent unfinished session in that workspace.
    let mut latest: HashMap<PathBuf, (u64, Option<usize>)> = HashMap::new();
    for (index, (_, task)) in tasks.iter().enumerate() {
        if task.source != "cli" || task.state == TaskState::Grin {
            continue;
        }
        let Some(hint) = task.window_hint.as_ref() else {
            continue;
        };
        if hint.pid.is_some() {
            continue;
        }
        let Some(cwd) = hint.workspace_path.as_deref() else {
            continue;
        };
        let cwd = Path::new(cwd)
            .canonicalize()
            .unwrap_or_else(|_| PathBuf::from(cwd));
        use std::collections::hash_map::Entry;
        match latest.entry(cwd) {
            Entry::Vacant(entry) => {
                entry.insert((task.updated_at, Some(index)));
            }
            Entry::Occupied(mut entry) => match task.updated_at.cmp(&entry.get().0) {
                std::cmp::Ordering::Greater => {
                    entry.insert((task.updated_at, Some(index)));
                }
                std::cmp::Ordering::Equal => entry.get_mut().1 = None,
                std::cmp::Ordering::Less => (),
            },
        }
    }
    for (cwd, (_, index)) in latest {
        let Some(index) = index else { continue };
        let mut pids = directories
            .get(&cwd)
            .into_iter()
            .flatten()
            .filter(|pid| !bound.contains(pid));
        if let (Some(pid), None) = (pids.next(), pids.next()) {
            set_pid(&mut tasks[index].1, *pid);
        }
    }
}

fn set_pid(task: &mut Task, pid: u32) {
    let Some(hint) = task.window_hint.as_mut() else {
        return;
    };
    hint.pid = Some(pid);
    hint.terminal_mux = mux(pid).map(|target| match target {
        Mux::Tmux { pane, .. } => format!("tmux:{pane}"),
        Mux::Kitty { window, .. } => format!("kitty:{window}"),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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
