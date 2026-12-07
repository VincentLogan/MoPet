use std::path::{Path, PathBuf};

use serde_json::Value;
use walkdir::WalkDir;

use super::logs::{
    client_root, percent, preview, timestamp, workspace_name, LogSession, RoundClock,
};
use crate::{
    platform::WindowHint,
    state::{Task, TaskState},
};

#[derive(Default)]
pub struct Codex {
    id: String,
    cwd: String,
    source: &'static str,
    hidden: bool,
    window: Option<u64>,
    turn: Option<String>,
    pending_prompt: Option<String>,
    task: Option<Task>,
    clock: RoundClock,
}

pub fn locate(root: &Path) -> Vec<PathBuf> {
    rollouts(root).collect()
}

pub fn session_root(home: &Path) -> PathBuf {
    client_root("MOPET_CODEX_DIR", "CODEX_HOME", home, ".codex", "sessions")
}

pub fn rollouts(root: &Path) -> impl Iterator<Item = PathBuf> {
    WalkDir::new(root)
        .max_depth(5)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry.file_type().is_file()
                && entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.starts_with("rollout-") && name.ends_with(".jsonl"))
        })
        .map(walkdir::DirEntry::into_path)
}

fn prompt_text(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty()
        && ![
            "<environment_context>",
            "<user_instructions>",
            "<permissions instructions>",
            "<collaboration_mode>",
            "<skill>",
            "# AGENTS.md instructions",
        ]
        .iter()
        .any(|prefix| text.starts_with(prefix))
}

fn user_prompt(kind: &str, phase: &str, payload: &Value) -> Option<String> {
    let text = if phase == "user_message" {
        payload["message"]
            .as_str()
            .filter(|text| prompt_text(text))?
    } else if kind == "response_item" && phase == "message" && payload["role"] == "user" {
        payload["content"].as_array()?.iter().find_map(|block| {
            (block["type"] == "input_text")
                .then(|| block["text"].as_str())
                .flatten()
                .filter(|text| prompt_text(text))
        })?
    } else {
        return None;
    };
    Some(preview(text, 40))
}

impl LogSession for Codex {
    fn record(&mut self, row: &Value, _file: &Path, modified: u64) {
        let payload = &row["payload"];
        let kind = row["type"].as_str().unwrap_or_default();
        let phase = payload["type"].as_str().unwrap_or(kind);
        let event_time = timestamp(&row["timestamp"]).unwrap_or(modified);
        let turn = payload["turn_id"].as_str();

        if kind == "session_meta" {
            self.hidden = payload["source"].get("subagent").is_some()
                || payload["source"]
                    .as_str()
                    .is_some_and(|source| source.contains("subagent"))
                || payload["parent_thread_id"].as_str().is_some()
                || payload["agent_path"]
                    .as_str()
                    .is_some_and(|path| path != "/root");
            if self.hidden {
                self.task = None;
                return;
            }
            self.id = payload["id"]
                .as_str()
                .or_else(|| payload["session_id"].as_str())
                .unwrap_or_default()
                .to_owned();
            self.cwd = payload["cwd"].as_str().unwrap_or_default().to_owned();
            let origin = payload["originator"]
                .as_str()
                .unwrap_or_default()
                .to_ascii_lowercase();
            self.source = match payload["source"].as_str() {
                Some("cli" | "exec" | "tui") => "cli",
                _ if origin.contains("desktop") => "desktop",
                _ if origin.contains("cli")
                    || origin.contains("tui")
                    || origin.contains("exec") =>
                {
                    "cli"
                }
                _ => "desktop",
            };
            self.window = payload["context_window"].as_u64();
        }
        if self.hidden || self.id.is_empty() {
            return;
        }
        if kind == "turn_context" {
            if let Some(path) = payload["cwd"].as_str() {
                self.cwd = path.to_owned();
                if let Some(task) = self.task.as_mut() {
                    task.project_name = workspace_name(path).unwrap_or_else(|| "Codex".into());
                    if let Some(hint) = task.window_hint.as_mut() {
                        hint.workspace_path = Some(path.to_owned());
                    }
                }
            }
            return;
        }
        let title = user_prompt(kind, phase, payload);
        let explicit_start = matches!(phase, "task_started" | "turn_started");
        if explicit_start
            && self.turn.is_none()
            && self.task.as_ref().is_some_and(|task| {
                task.state == TaskState::Work
                    && task.title != "Codex 任务"
                    && event_time.abs_diff(task.started_at) <= 2_000
            })
        {
            self.turn = turn.map(str::to_owned);
            self.window = payload["model_context_window"].as_u64().or(self.window);
        } else if explicit_start
            || (title.is_some()
                && self.task.as_ref().is_none_or(|task| {
                    task.state == TaskState::Grin
                        && !(turn.is_some() && self.turn.as_deref() == turn)
                }))
        {
            let started = timestamp(&payload["started_at"]).unwrap_or(event_time);
            let started = self
                .task
                .as_ref()
                .map_or(started, |task| started.max(task.started_at + 1));
            self.window = payload["model_context_window"].as_u64().or(self.window);
            self.turn = turn.map(str::to_owned);
            self.pending_prompt = None;
            self.clock.reset();
            self.task = Some(Task {
                task_id: format!("codex:{}", self.id),
                agent_id: "codex".into(),
                source: self.source.into(),
                state: TaskState::Work,
                title: "Codex 任务".into(),
                project_name: workspace_name(&self.cwd).unwrap_or_else(|| "Codex".into()),
                started_at: started,
                duration_sec: 0,
                context_pct: None,
                updated_at: started,
                window_hint: Some(WindowHint {
                    workspace_path: (!self.cwd.is_empty()).then(|| self.cwd.clone()),
                    ..Default::default()
                }),
            });
        }
        if self
            .turn
            .as_deref()
            .zip(turn)
            .is_some_and(|(current, event)| current != event)
        {
            return;
        }
        let Some(task) = self.task.as_mut() else {
            return;
        };
        // Some CLI versions append usage after the final assistant message.
        // Keep that telemetry without resetting the already-frozen round.
        if phase == "token_count" || kind == "token_usage_record" {
            let info = &payload["info"];
            self.window = info["model_context_window"].as_u64().or(self.window);
            let usage = if phase == "token_count" {
                &info["last_token_usage"]
            } else {
                &payload["usage"]
            };
            if let Some((used, limit)) = usage["input_tokens"]
                .as_u64()
                .or_else(|| usage["total_tokens"].as_u64())
                .zip(self.window)
            {
                task.context_pct = percent(used, limit);
            }
            return;
        }
        if task.state == TaskState::Grin {
            return;
        }
        if let Some(title) = title {
            task.title = title;
        }
        if kind == "response_item" {
            match (phase, payload["name"].as_str()) {
                (
                    "function_call" | "custom_tool_call",
                    Some("request_user_input" | "request_permissions"),
                ) => {
                    self.pending_prompt = payload["call_id"].as_str().map(str::to_owned);
                    self.clock.advance(task, TaskState::Wait, event_time);
                }
                ("function_call_output" | "custom_tool_call_output", _)
                    if self
                        .pending_prompt
                        .as_deref()
                        .zip(payload["call_id"].as_str())
                        .is_some_and(|(waiting, output)| waiting == output) =>
                {
                    self.pending_prompt = None;
                    self.clock.advance(task, TaskState::Work, event_time);
                }
                ("message", _)
                    if payload["role"].as_str() == Some("assistant")
                        && payload["phase"].as_str() == Some("final_answer")
                        && task.state == TaskState::Work =>
                {
                    self.clock.advance(task, TaskState::Grin, event_time);
                }
                _ => (),
            }
            return;
        }
        match phase {
            "user_message" => {
                if task.state == TaskState::Wait {
                    self.clock.advance(task, TaskState::Work, event_time);
                }
            }
            "exec_approval_request"
            | "patch_approval_request"
            | "request_user_input"
            | "approval_requested"
            | "request_permissions" => {
                self.clock.advance(task, TaskState::Wait, event_time);
            }
            "exec_command_begin"
            | "patch_apply_begin"
            | "user_input_received"
            | "approval_response" => {
                self.clock.advance(task, TaskState::Work, event_time);
            }
            "task_complete" | "turn_complete" | "turn_aborted" => {
                // Preserve paused time in the same way as the other adapters.
                let completed = timestamp(&payload["completed_at"]).unwrap_or(event_time);
                self.clock.advance(task, TaskState::Grin, completed);
            }
            _ => {}
        }
    }

    fn task(&self) -> Option<Task> {
        self.task.clone()
    }
}
