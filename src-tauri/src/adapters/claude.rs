use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use serde_json::Value;
use walkdir::WalkDir;

use super::logs::{
    client_root, percent, preview, timestamp, workspace_name, LogSession, RoundClock,
};
use crate::{
    platform::WindowHint,
    state::{Task, TaskState},
};

const NAME: &str = "Claude Code";

#[derive(Default)]
pub struct Claude {
    task: Option<Task>,
    clock: RoundClock,
    workspace: Option<String>,
    desktop: bool,
    pending: HashSet<String>,
    waiting: bool,
}

pub fn root(home: &Path) -> PathBuf {
    client_root(
        "MOPET_CLAUDE_DIR",
        "CLAUDE_CONFIG_DIR",
        home,
        ".claude",
        "projects",
    )
}

pub fn locate(root: &Path) -> Vec<PathBuf> {
    // Each encoded project owns top-level transcripts. Subagents live below
    // a session directory or have an agent-* transcript name.
    WalkDir::new(root)
        .min_depth(2)
        .max_depth(2)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry.file_type().is_file()
                && entry.path().extension().is_some_and(|ext| ext == "jsonl")
                && entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| !name.starts_with("agent-") && !name.starts_with('.'))
                && !entry
                    .path()
                    .parent()
                    .and_then(Path::file_name)
                    .is_some_and(|name| name == "subagents")
        })
        .map(|entry| entry.into_path())
        .collect()
}

fn human_text(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty()
        && ![
            "<system-reminder>",
            "<local-command-",
            "<command-name>",
            "<synthetic>",
            "<task-notification>",
            "[Request interrupted by user",
            "This session is being continued from a previous conversation",
        ]
        .iter()
        .any(|prefix| text.starts_with(prefix))
}

fn interaction(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "askuserquestion"
            | "exitplanmode"
            | "requestapproval"
            | "requestpermission"
            | "request_user_input"
            | "request_approval"
    )
}

fn context(row: &Value, message: &Value) -> Option<u8> {
    let usage = &message["usage"];
    let used = usage["input_tokens"]
        .as_u64()?
        .saturating_add(usage["cache_read_input_tokens"].as_u64().unwrap_or(0))
        .saturating_add(usage["cache_creation_input_tokens"].as_u64().unwrap_or(0));
    let limit = [message, row, usage]
        .into_iter()
        .find_map(|value| value["context_window"].as_u64())
        .unwrap_or_else(|| {
            if message["model"]
                .as_str()
                .is_some_and(|name| name.to_ascii_lowercase().contains("1m"))
            {
                1_000_000
            } else {
                200_000
            }
        });
    percent(used, limit)
}

impl LogSession for Claude {
    fn record(&mut self, row: &Value, file: &Path, modified: u64) {
        if row["isSidechain"].as_bool() == Some(true) || row["isMeta"].as_bool() == Some(true) {
            return;
        }
        if let Some(cwd) = row["cwd"]
            .as_str()
            .filter(|cwd| Path::new(cwd).is_absolute())
        {
            if self.workspace.as_deref() != Some(cwd) {
                self.workspace = Some(cwd.into());
            }
        }
        self.desktop |= ["entrypoint", "client"]
            .into_iter()
            .filter_map(|field| row[field].as_str())
            .map(str::to_ascii_lowercase)
            .any(|client| {
                ["desktop", "ide", "vscode", "jetbrains"]
                    .iter()
                    .any(|id| client.contains(id))
            });
        let source = if self.desktop { "desktop" } else { "cli" };
        let project = self
            .workspace
            .as_deref()
            .and_then(workspace_name)
            .or_else(|| {
                // Hyphens in an encoded project are ambiguous. Use it as a label only.
                let label = file.parent()?.file_name()?.to_str()?.trim_matches('-');
                (!label.is_empty()).then(|| preview(label, 64))
            })
            .unwrap_or_else(|| NAME.into());
        let time = timestamp(&row["timestamp"]).unwrap_or(modified);
        let kind = row["type"].as_str().unwrap_or_default();
        let message = row
            .get("message")
            .filter(|message| message.is_object())
            .unwrap_or(row);
        let content = &message["content"];
        let blocks = content.as_array().map(Vec::as_slice).unwrap_or_default();

        if kind == "user" && row["isSynthetic"].as_bool() != Some(true) {
            let input = content
                .as_str()
                .into_iter()
                .chain(blocks.iter().filter_map(|block| {
                    (block["type"] == "text")
                        .then(|| block["text"].as_str())
                        .flatten()
                }))
                .find(|text| human_text(text));
            if let Some(input) = input {
                let id = row["sessionId"]
                    .as_str()
                    .filter(|id| !id.is_empty())
                    .or_else(|| file.file_stem().and_then(|stem| stem.to_str()));
                let Some(id) = id else { return };
                self.pending.clear();
                self.waiting = false;
                self.clock.reset();
                self.task = Some(Task {
                    task_id: format!("claude:{id}"),
                    agent_id: "claude".into(),
                    source: source.into(),
                    state: TaskState::Work,
                    title: preview(input, 40),
                    project_name: project,
                    started_at: time,
                    duration_sec: 0,
                    context_pct: None,
                    updated_at: time,
                    window_hint: Some(WindowHint {
                        workspace_path: self.workspace.clone(),
                        ..Default::default()
                    }),
                });
                return;
            }
        }
        let Some(task) = self.task.as_mut() else {
            return;
        };
        if task.source != source {
            task.source = source.into();
        }
        if let Some(hint) = &mut task.window_hint {
            if hint.workspace_path != self.workspace {
                hint.workspace_path.clone_from(&self.workspace);
                task.project_name = project;
            }
        }
        if task.state == TaskState::Grin {
            return;
        }
        let subtype = row["subtype"].as_str().unwrap_or_default();
        let next = match kind {
            "user" => {
                let mut answered = false;
                for block in blocks.iter().filter(|block| block["type"] == "tool_result") {
                    if let Some(id) = block["tool_use_id"].as_str() {
                        answered |= self.pending.remove(id);
                    }
                }
                (answered && self.pending.is_empty() && !self.waiting).then_some(TaskState::Work)
            }
            "assistant" => {
                if let Some(pct) = context(row, message) {
                    task.context_pct = Some(pct);
                }
                for block in blocks.iter().filter(|block| {
                    block["type"] == "tool_use" && block["name"].as_str().is_some_and(interaction)
                }) {
                    if let Some(id) = block["id"].as_str() {
                        self.pending.insert(id.into());
                    } else {
                        self.waiting = true;
                    }
                }
                if self.waiting || !self.pending.is_empty() {
                    Some(TaskState::Wait)
                } else if matches!(
                    message["stop_reason"].as_str(),
                    Some("end_turn" | "max_tokens")
                ) {
                    Some(TaskState::Grin)
                } else {
                    None
                }
            }
            "system"
                if matches!(
                    subtype,
                    "permission_request"
                        | "permission_prompt"
                        | "approval_request"
                        | "waiting_for_approval"
                ) || row["waitingForPermission"].as_bool() == Some(true) =>
            {
                if let Some(id) = row["tool_use_id"]
                    .as_str()
                    .or_else(|| row["toolUseId"].as_str())
                {
                    self.pending.insert(id.into());
                } else {
                    self.waiting = true;
                }
                Some(TaskState::Wait)
            }
            "system"
                if matches!(
                    subtype,
                    "permission_resolved" | "approval_resolved" | "permission_granted"
                ) =>
            {
                if let Some(id) = row["tool_use_id"]
                    .as_str()
                    .or_else(|| row["toolUseId"].as_str())
                {
                    self.pending.remove(id);
                } else {
                    self.waiting = false;
                }
                (task.state == TaskState::Wait && self.pending.is_empty() && !self.waiting)
                    .then_some(TaskState::Work)
            }
            "system"
                if task.state == TaskState::Work
                    && matches!(subtype, "turn_duration" | "stop_hook_summary") =>
            {
                Some(TaskState::Grin)
            }
            _ => None,
        };
        if let Some(next) = next {
            if task.state != next {
                self.clock.advance(task, next, time);
            }
        }
    }

    fn task(&self) -> Option<Task> {
        self.task.clone()
    }
}
