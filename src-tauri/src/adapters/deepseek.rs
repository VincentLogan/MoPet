use std::{
    collections::{HashMap, HashSet},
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

const NAME: &str = "DeepSeek Harness";
const UNTITLED: &str = "DeepSeek Harness 任务";

#[derive(Default)]
pub struct DeepSeek {
    task: Option<Task>,
    clock: RoundClock,
    id: Option<String>,
    workspace: Option<String>,
    source: Option<&'static str>,
    hidden: bool,
    inherited: bool,
    inherited_count: Option<u64>,
    explicit_turn: bool,
    turn: Option<String>,
    pending: HashSet<String>,
    anonymous_request: bool,
    context_window: Option<u64>,
}

pub fn root(home: &Path) -> PathBuf {
    client_root("MOPET_DEEPSEEK_DIR", "DSH_HOME", home, ".dsh", "sessions")
}

fn basename(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    name.strip_suffix(".jsonl.zstd")
        .or_else(|| name.strip_suffix(".jsonl"))
}

fn generation(name: &str) -> Option<u32> {
    if name == "session" {
        return Some(0);
    }
    name.strip_prefix("session.v")?.parse().ok()
}

pub fn locate(root: &Path) -> Vec<PathBuf> {
    let mut generations: HashMap<PathBuf, (u32, bool, PathBuf)> = HashMap::new();
    let mut other = Vec::new();
    for entry in WalkDir::new(root)
        .into_iter()
        .filter_entry(|entry| {
            entry.depth() == 0
                || entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| !name.starts_with('.') && name != "subagents")
        })
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
    {
        let path = entry.into_path();
        let Some(name) = basename(&path) else {
            continue;
        };
        if let Some(version) = generation(name) {
            let dir = path.parent().unwrap_or(root).to_path_buf();
            let compressed = path.extension().is_some_and(|ext| ext == "zstd");
            let previous = generations
                .entry(dir)
                .or_insert_with(|| (version, compressed, path.clone()));
            if (version, compressed) > (previous.0, previous.1) {
                *previous = (version, compressed, path);
            }
        } else {
            other.push(path);
        }
    }
    other.retain(|path| {
        path.parent()
            .is_none_or(|dir| !generations.contains_key(dir))
    });
    other.extend(generations.into_values().map(|(_, _, path)| path));
    other
}

fn child(record: &Value) -> bool {
    record["isSubagent"].as_bool() == Some(true)
        || record["parentSessionId"].is_string()
        || record["parent_session_id"].is_string()
        || record["delegationDepth"]
            .as_u64()
            .is_some_and(|depth| depth > 0)
        || ["source", "origin"]
            .into_iter()
            .filter_map(|key| {
                record[key]
                    .as_str()
                    .or_else(|| record[key]["kind"].as_str())
            })
            .any(|value| value.to_ascii_lowercase().contains("subagent"))
}

fn first_text<'a>(value: &'a Value, fields: &[&str]) -> Option<&'a str> {
    fields
        .iter()
        .filter_map(|field| value[field].as_str())
        .find(|text| !text.trim().is_empty())
}

fn value_id(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .or_else(|| value.as_u64().map(|id| id.to_string()))
}

fn read_title(value: &Value) -> Option<String> {
    let content = value.get("content").unwrap_or(&value["message"]["content"]);
    let input = first_text(value, &["text", "prompt", "title"])
        .or_else(|| content.as_str())
        .or_else(|| {
            content.as_array()?.iter().find_map(|block| {
                matches!(block["type"].as_str(), Some("text" | "input_text"))
                    .then(|| block["text"].as_str())
                    .flatten()
            })
        });
    input
        .map(|text| preview(text, 40))
        .filter(|text| !text.is_empty())
}

fn has_tool_calls(message: &Value) -> bool {
    ["toolCalls", "tool_calls", "pendingToolCalls"]
        .into_iter()
        .any(|key| {
            message[key]
                .as_array()
                .is_some_and(|calls| !calls.is_empty())
        })
        || message["content"].as_array().is_some_and(|blocks| {
            blocks.iter().any(|block| {
                matches!(
                    block["type"].as_str(),
                    Some("tool-call" | "tool_use" | "tool_call")
                )
            })
        })
}

fn finished(message: &Value) -> bool {
    ["final", "completed"]
        .into_iter()
        .any(|key| message[key].as_bool() == Some(true))
        || ["finishReason", "finish_reason", "stop_reason", "status"]
            .into_iter()
            .any(|key| {
                let value = &message[key];
                matches!(
                    value.as_str().or_else(|| value["kind"].as_str()),
                    Some(
                        "stop" | "completed" | "end_turn" | "max_tokens" | "length" | "max-tokens"
                    )
                )
            })
}

fn request_id(data: &Value) -> Option<String> {
    [
        "requestId",
        "approvalId",
        "id",
        "callId",
        "toolCallId",
        "tool_use_id",
    ]
    .into_iter()
    .find_map(|key| value_id(&data[key]))
}

fn ask_tool(name: &str) -> bool {
    matches!(
        name,
        "ask_user" | "ask_user_question" | "request_user_input"
    )
}

fn context(data: &Value, limit: u64) -> Option<u8> {
    let usage = data.get("usage").or_else(|| data["message"].get("usage"))?;
    let counter = |keys: &[&str]| keys.iter().find_map(|key| usage[key].as_u64());
    let cached = counter(&[
        "cacheReadTokens",
        "cache_read_input_tokens",
        "cache_read_tokens",
        "cache_hit_tokens",
    ]);
    let write = counter(&[
        "cacheWriteTokens",
        "cache_creation_input_tokens",
        "cache_write_tokens",
    ])
    .unwrap_or(0);
    let used = if let Some(input) = counter(&["inputTokens", "input_tokens"]) {
        input
            .saturating_add(
                cached
                    .or_else(|| usage["prompt_cache_hit_tokens"].as_u64())
                    .unwrap_or(0),
            )
            .saturating_add(write)
    } else if let Some(total) = counter(&["prompt_tokens"]) {
        // DeepSeek wire prompt_tokens is already inclusive of prompt_cache_hit_tokens.
        total
            .saturating_add(cached.unwrap_or(0))
            .saturating_add(write)
    } else {
        usage["prompt_cache_miss_tokens"]
            .as_u64()?
            .saturating_add(usage["prompt_cache_hit_tokens"].as_u64().unwrap_or(0))
    };
    percent(used, limit)
}

impl DeepSeek {
    fn start(&mut self, file: &Path, title: Option<String>, turn: Option<String>, time: u64) {
        self.clock.reset();
        self.turn = turn;
        self.pending.clear();
        self.anonymous_request = false;
        let fallback = || {
            let name = basename(file).unwrap_or("session");
            let parent = file
                .parent()
                .and_then(Path::file_name)
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            let project = file
                .parent()
                .and_then(Path::parent)
                .and_then(Path::file_name)
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            if generation(name).is_some() && !parent.is_empty() {
                format!("{project}/{parent}")
            } else {
                format!("{parent}/{name}")
            }
        };
        let id = self.id.get_or_insert_with(fallback);
        self.task = Some(Task {
            task_id: format!("dsh:{id}"),
            agent_id: "deepseek".into(),
            source: self.source.unwrap_or("desktop").into(),
            state: TaskState::Work,
            title: title.unwrap_or_else(|| UNTITLED.into()),
            project_name: self
                .workspace
                .as_deref()
                .and_then(workspace_name)
                .unwrap_or_else(|| NAME.into()),
            started_at: time,
            duration_sec: 0,
            context_pct: None,
            updated_at: time,
            window_hint: Some(WindowHint {
                workspace_path: self.workspace.clone(),
                detect_cli: self.source.is_none(),
                ..Default::default()
            }),
        });
    }
}

impl LogSession for DeepSeek {
    fn record(&mut self, row: &Value, file: &Path, modified: u64) {
        let kind = row["type"].as_str().unwrap_or_default();
        let data = row
            .get("data")
            .or_else(|| row.get("payload"))
            .filter(|data| data.is_object())
            .unwrap_or(row);
        let header = matches!(
            kind,
            "session" | "session/start" | "session/meta" | "session/header" | "session_meta"
        );
        if child(row) || child(data) {
            self.hidden |= header;
            return;
        }
        if self.hidden {
            return;
        }
        if header {
            self.inherited = data["isSeeded"].as_bool() == Some(true);
            self.inherited_count = data["inheritedEventCount"].as_u64();
        }
        if self.inherited {
            if kind == "session/end-seed" && data["inherited"].as_bool() == Some(true) {
                self.inherited = false;
                return;
            } else if self
                .inherited_count
                .zip(row["seq"].as_u64())
                .is_some_and(|(cut, seq)| seq >= cut)
            {
                self.inherited = false;
            } else if !header {
                return;
            }
        }
        if let Some(id) = first_text(data, &["sessionId", "session_id"])
            .or_else(|| first_text(row, &["sessionId", "session_id"]))
            .or_else(|| header.then(|| first_text(data, &["id"])).flatten())
        {
            if self.id.as_deref() != Some(id) {
                self.id = Some(id.into());
            }
        }
        if let Some(path) = first_text(data, &["cwd", "workspacePath", "workspace_path"])
            .or_else(|| first_text(row, &["cwd", "workspacePath", "workspace_path"]))
            .filter(|path| Path::new(path).is_absolute())
        {
            if self.workspace.as_deref() != Some(path) {
                self.workspace = Some(path.into());
            }
        }
        if let Some(source) = first_text(data, &["client", "entrypoint", "source"])
            .or_else(|| first_text(row, &["client", "entrypoint", "source"]))
        {
            let source = source.to_ascii_lowercase();
            if ["desktop", "web", "ide"]
                .iter()
                .any(|label| source == *label || source.starts_with(&format!("{label}-")))
            {
                self.source = Some("desktop");
            } else if matches!(source.as_str(), "cli" | "terminal" | "tui") {
                self.source = Some("cli");
            }
        }
        let message = data
            .get("message")
            .filter(|message| message.is_object())
            .unwrap_or(data);
        if let Some(limit) = [data, row, message, &data["usage"]]
            .iter()
            .find_map(|value| {
                value["context_window"]
                    .as_u64()
                    .or_else(|| value["contextWindow"].as_u64())
                    .filter(|&limit| limit > 0)
            })
        {
            self.context_window = Some(limit);
        }
        let time = ["time", "timestamp", "createdAt"]
            .into_iter()
            .find_map(|key| timestamp(&row[key]))
            .or_else(|| timestamp(&data["timestamp"]))
            .unwrap_or(modified);
        let turn = value_id(&data["turn"]).or_else(|| value_id(&data["turnId"]));

        if let Some(task) = self.task.as_mut() {
            if let Some(source) = self.source {
                if task.source != source {
                    task.source = source.into();
                }
            }
            if let Some(hint) = &mut task.window_hint {
                hint.detect_cli = self.source.is_none();
                if hint.workspace_path != self.workspace {
                    hint.workspace_path.clone_from(&self.workspace);
                    task.project_name = self
                        .workspace
                        .as_deref()
                        .and_then(workspace_name)
                        .unwrap_or_else(|| NAME.into());
                }
            }
        }

        if kind == "turn/start" {
            if turn.is_none() || self.turn != turn || self.task.is_none() {
                self.explicit_turn = true;
                self.start(file, read_title(data), turn, time);
            }
            return;
        }
        if kind == "user/message" {
            let source = message["source"]
                .as_str()
                .or_else(|| message["source"]["kind"].as_str())
                .unwrap_or_default();
            if matches!(
                source,
                "" | "user" | "human" | "prompt" | "cli" | "desktop" | "web" | "ide"
            ) && message["isSynthetic"].as_bool() != Some(true)
            {
                let title = read_title(message);
                let active = self
                    .task
                    .as_ref()
                    .is_some_and(|task| task.state != TaskState::Grin);
                let belongs = self
                    .turn
                    .as_ref()
                    .zip(turn.as_ref())
                    .map_or(self.explicit_turn, |(current, incoming)| {
                        current == incoming
                    });
                if !active || !belongs {
                    if title.is_some() {
                        self.explicit_turn = false;
                        self.start(file, title, turn, time);
                    }
                } else if let Some(task) = self.task.as_mut() {
                    if let Some(title) = title.filter(|_| task.title == UNTITLED) {
                        task.title = title;
                    }
                }
            }
            return;
        }
        let Some(task) = self.task.as_mut() else {
            return;
        };
        if self
            .turn
            .as_ref()
            .zip(turn.as_ref())
            .is_some_and(|(current, incoming)| current != incoming)
        {
            return;
        }
        if let Some(pct) = context(data, self.context_window.unwrap_or(128_000)) {
            task.context_pct = Some(pct);
        }
        if task.state == TaskState::Grin {
            return;
        }
        let next = match kind {
            "approval/asked" | "user/input_requested" | "ask_user" | "user/question_asked" => {
                if let Some(id) = request_id(data) {
                    self.pending.insert(id);
                } else {
                    self.anonymous_request = true;
                }
                Some(TaskState::Wait)
            }
            "tool/call" if first_text(data, &["name", "toolName"]).is_some_and(ask_tool) => {
                if let Some(id) = value_id(&data["callId"]).or_else(|| request_id(data)) {
                    self.pending.insert(id);
                } else {
                    self.anonymous_request = true;
                }
                Some(TaskState::Wait)
            }
            "approval/decided"
            | "approval/resolved"
            | "approval/granted"
            | "user/input_resolved"
            | "user/question_answered"
            | "tool/result" => {
                let id = if kind == "tool/result" {
                    value_id(&message["toolCallId"])
                        .or_else(|| value_id(&message["source"]["callId"]))
                        .or_else(|| request_id(data))
                } else {
                    request_id(data)
                };
                if let Some(id) = id {
                    self.pending.remove(&id);
                }
                if self.pending.is_empty() {
                    self.anonymous_request = false;
                }
                (self.pending.is_empty() && !self.anonymous_request).then_some(TaskState::Work)
            }
            "turn/end" | "turn/cancelled" | "turn/aborted" | "session/error" => {
                Some(TaskState::Grin)
            }
            "assistant/message" if self.pending.is_empty() && !self.anonymous_request => {
                if !has_tool_calls(message)
                    && !has_tool_calls(data)
                    && (finished(message) || finished(data))
                {
                    Some(TaskState::Grin)
                } else {
                    Some(TaskState::Work)
                }
            }
            "tools/pre-execute" | "tools/execute" | "tools/post-execute" | "tool/call"
            | "step/start"
                if self.pending.is_empty() && !self.anonymous_request =>
            {
                Some(TaskState::Work)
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
        (!self.hidden).then(|| self.task.clone()).flatten()
    }
}
