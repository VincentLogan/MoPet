use std::{
    fs,
    path::{Path, PathBuf},
};

use serde_json::Value;

use super::logs::{percent, preview, timestamp, workspace_name, LogSession, RoundClock};
use crate::{
    platform::WindowHint,
    state::{Task, TaskState},
};

#[derive(Default)]
pub struct Antigravity {
    conversation: bool,
    task: Option<Task>,
    clock: RoundClock,
}

pub fn locate(root: &Path) -> Vec<PathBuf> {
    fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path().join(".system_generated/logs/transcript.jsonl"))
        .collect()
}

impl LogSession for Antigravity {
    fn record(&mut self, row: &Value, path: &Path, modified: u64) {
        let row = row
            .get("step")
            .filter(|step| step.is_object())
            .unwrap_or(row);
        let kind = row["type"].as_str().unwrap_or_default();
        let status = row["status"].as_str().unwrap_or_default();
        let time = timestamp(&row["created_at"]).unwrap_or(modified);
        if kind == "USER_INPUT" {
            let content = row["content"].as_str().unwrap_or_default();
            if !self.conversation
                && row["source"]
                    .as_str()
                    .is_some_and(|source| source != "USER_EXPLICIT")
            {
                return;
            }
            if content.starts_with("The following is a <SYSTEM_MESSAGE>") {
                return;
            }
            let Some(id) = path
                .ancestors()
                .nth(3)
                .and_then(Path::file_name)
                .and_then(|id| id.to_str())
            else {
                return;
            };
            self.conversation = true;
            let request = tag(content, "USER_REQUEST")
                .unwrap_or_else(|| content.split('<').next().unwrap_or_default());
            let title = preview(request, 40);
            let metadata = tag(content, "ADDITIONAL_METADATA").unwrap_or_default();
            let workspace = ["workspace_path", "cwd", "project_path"]
                .into_iter()
                .find_map(|key| row[key].as_str())
                .or_else(|| tag(metadata, "WORKSPACE_PATH"))
                .map(|path| path.trim().to_owned());
            let project = workspace
                .as_deref()
                .and_then(workspace_name)
                .or_else(|| row["project_name"].as_str().map(|name| preview(name, 64)));
            self.clock.reset();
            self.task = Some(Task {
                task_id: format!("ag:{id}"),
                agent_id: "antigravity".into(),
                source: "desktop".into(),
                state: TaskState::Work,
                title: if title.is_empty() {
                    "Antigravity 任务".into()
                } else {
                    title
                },
                project_name: project.unwrap_or_else(|| "Antigravity".into()),
                started_at: time,
                duration_sec: 0,
                context_pct: None,
                updated_at: time,
                window_hint: Some(WindowHint {
                    title: Some("Antigravity".into()),
                    workspace_path: workspace,
                    ..Default::default()
                }),
            });
            return;
        }
        let Some(task) = self.task.as_mut() else {
            return;
        };
        if task.state == TaskState::Grin || kind == "SYSTEM_MESSAGE" {
            return;
        }
        let tools = row["tool_calls"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let asks = tools.iter().any(|call| {
            matches!(
                call["name"]
                    .as_str()
                    .or_else(|| call["function"]["name"].as_str()),
                Some("ask_question" | "request_user_input" | "request_approval")
            )
        });
        let waiting = matches!(
            status,
            "WAITING"
                | "WAITING_FOR_USER"
                | "WAITING_FOR_APPROVAL"
                | "PENDING_APPROVAL"
                | "REQUIRES_ACTION"
        ) || matches!(kind, "USER_FEEDBACK_REQUEST" | "APPROVAL_REQUEST")
            || row["waiting_for_feedback"].as_bool() == Some(true)
            || row["pending_review"].as_bool() == Some(true)
            || asks;
        let next = if waiting {
            Some(TaskState::Wait)
        } else if (kind == "PLANNER_RESPONSE"
            && tools.is_empty()
            && status == "DONE"
            && row["content"]
                .as_str()
                .is_some_and(|content| !content.trim().is_empty()))
            || kind == "ERROR_MESSAGE"
        {
            Some(TaskState::Grin)
        } else if matches!(kind, "PLANNER_RESPONSE" | "TOOL_RESULT" | "TOOL_RESPONSE")
            || (kind == "GENERIC" && task.state == TaskState::Work)
        {
            Some(TaskState::Work)
        } else {
            None
        };
        if kind == "PLANNER_RESPONSE" {
            let window = row["context_window"].as_u64().or_else(|| {
                let model = row["model"].as_str()?.to_lowercase();
                if model.contains("gemini") {
                    Some(1_048_576)
                } else if model.contains("claude") {
                    Some(200_000)
                } else if model.contains("gpt") {
                    Some(128_000)
                } else {
                    None
                }
            });
            if let Some((used, limit)) = row["input_tokens"].as_u64().zip(window) {
                task.context_pct = percent(
                    used.saturating_add(row["cache_read_tokens"].as_u64().unwrap_or(0)),
                    limit,
                );
            }
        }
        if let Some(next) = next {
            self.clock.advance(task, next, time);
        }
    }

    fn task(&self) -> Option<Task> {
        self.task.clone()
    }
}

fn tag<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    Some(
        text.split_once(&format!("<{name}>"))?
            .1
            .split_once(&format!("</{name}>"))?
            .0,
    )
}
