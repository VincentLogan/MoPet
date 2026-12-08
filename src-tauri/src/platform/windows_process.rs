use std::{
    collections::{HashMap, HashSet},
    mem::size_of,
    os::windows::io::AsRawHandle,
    path::PathBuf,
};

use windows_sys::Win32::{
    Foundation::STILL_ACTIVE,
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
        Threading::{
            GetExitCodeProcess, OpenProcess, QueryFullProcessImageNameW,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
    },
};

use super::windows::owned_handle;
use crate::state::Task;

pub struct Process {
    parent: u32,
    image: String,
}

pub fn snapshot() -> HashMap<u32, Process> {
    let mut processes = HashMap::new();
    let Some(snapshot) = owned_handle(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) })
    else {
        return processes;
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let handle = snapshot.as_raw_handle();
    let mut found = unsafe { Process32FirstW(handle, &mut entry) };
    while found != 0 {
        let end = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        processes.insert(
            entry.th32ProcessID,
            Process {
                parent: entry.th32ParentProcessID,
                image: String::from_utf16_lossy(&entry.szExeFile[..end]).to_ascii_lowercase(),
            },
        );
        found = unsafe { Process32NextW(handle, &mut entry) };
    }
    processes
}

pub fn ancestors(mut pid: u32, processes: &HashMap<u32, Process>) -> Vec<u32> {
    let mut ancestry = Vec::new();
    while pid != 0 && !ancestry.contains(&pid) {
        ancestry.push(pid);
        pid = processes.get(&pid).map_or(0, |process| process.parent);
    }
    ancestry
}

pub fn image_name(pid: u32) -> Option<String> {
    let handle = owned_handle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) })?;
    let mut path = vec![0u16; 32_768];
    let mut length = path.len() as u32;
    if unsafe {
        QueryFullProcessImageNameW(handle.as_raw_handle(), 0, path.as_mut_ptr(), &mut length)
    } == 0
    {
        return None;
    }
    let last = path[..length as usize]
        .rsplit(|&c| c == b'\\' as u16 || c == b'/' as u16)
        .next()?;
    Some(String::from_utf16_lossy(last).to_ascii_lowercase())
}

pub fn process_alive(pid: u32) -> bool {
    let Some(handle) =
        owned_handle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) })
    else {
        return false;
    };
    let mut code = 0;
    unsafe {
        GetExitCodeProcess(handle.as_raw_handle(), &mut code) != 0 && code == STILL_ACTIVE as u32
    }
}

fn cli_agent(image: &str) -> Option<&'static str> {
    match image {
        "agy.exe" => Some("antigravity"),
        "codex.exe" => Some("codex"),
        "claude.exe" => Some("claude"),
        "dsh.exe" | "deepseek-harness.exe" => Some("deepseek"),
        _ => None,
    }
}

fn cli_host(image: &str) -> bool {
    matches!(
        image,
        "cmd.exe"
            | "pwsh.exe"
            | "powershell.exe"
            | "windowsterminal.exe"
            | "wezterm-gui.exe"
            | "alacritty.exe"
            | "mintty.exe"
            | "openconsole.exe"
            | "conhost.exe"
    )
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
    let processes = snapshot();
    let mut candidates: HashMap<&str, Vec<u32>> = HashMap::new();
    for (&pid, process) in &processes {
        if let Some(agent) = cli_agent(&process.image) {
            if ancestors(process.parent, &processes)
                .into_iter()
                .any(|parent| {
                    processes
                        .get(&parent)
                        .is_some_and(|parent| cli_host(&parent.image))
                })
            {
                candidates.entry(agent).or_default().push(pid);
            }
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
