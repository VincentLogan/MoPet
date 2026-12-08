mod cancellation;

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use serde_json::Value;

use super::logs::{
    percent, preview, timestamp, workspace_name, LogAdapter, LogSession, RoundClock,
};
use crate::{
    platform::WindowHint,
    state::{Task, TaskState},
};

const WORK_IDLE_MS: u64 = 180_000;

#[derive(Default)]
pub struct Antigravity {
    task: Option<Task>,
    clock: RoundClock,
    compact_round: bool,
    last_context_window: Option<u64>,
    subagents: HashSet<String>,
}

pub fn adapter(home: &Path, now: u64) -> LogAdapter<Antigravity> {
    let desktop = std::env::var_os("MOPET_ANTIGRAVITY_DIR").filter(|path| !path.is_empty());
    let cli = std::env::var_os("MOPET_ANTIGRAVITY_CLI_DIR").filter(|path| !path.is_empty());
    let mut adapter = LogAdapter::new(
        desktop
            .as_ref()
            .map_or_else(|| home.join(".gemini/antigravity/brain"), PathBuf::from),
        locate,
        now,
    )
    .with_work_idle_ms(WORK_IDLE_MS);
    if desktop.is_none() {
        adapter = adapter.with_root(home.join(".gemini/antigravity-ide/brain"), false);
    }
    if desktop.is_none() || cli.is_some() {
        adapter = adapter.with_root(
            cli.map_or_else(|| home.join(".gemini/antigravity-cli/brain"), PathBuf::from),
            true,
        );
    }
    let language_logs = std::env::var_os("MOPET_ANTIGRAVITY_LOG")
        .filter(|path| !path.is_empty())
        .map(|path| vec![PathBuf::from(path)])
        .unwrap_or_else(|| {
            if desktop.is_some() {
                return Vec::new();
            }
            if cfg!(target_os = "windows") {
                return ["APPDATA", "LOCALAPPDATA"]
                    .into_iter()
                    .filter_map(std::env::var_os)
                    .filter(|path| !path.is_empty())
                    .map(|path| PathBuf::from(path).join("Antigravity/logs/language_server.log"))
                    .collect();
            }
            cfg!(target_os = "linux")
                .then(|| {
                    let config = std::env::var_os("XDG_CONFIG_HOME")
                        .filter(|path| Path::new(path).is_absolute())
                        .map_or_else(|| home.join(".config"), PathBuf::from);
                    config.join("Antigravity/logs/language_server.log")
                })
                .into_iter()
                .collect()
        });
    if !language_logs.is_empty() {
        let mut cancellations = cancellation::CancellationLog::new(language_logs);
        adapter =
            adapter.with_task_filter(move |tasks, now| cancellations.remove_cancelled(tasks, now));
    }
    adapter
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
    fn record(&mut self, record: &Value, path: &Path, modified: u64) {
        let row = record
            .get("step")
            .filter(|step| step.is_object())
            .unwrap_or(record);
        let kind = row["type"].as_str().unwrap_or_default();
        let status = row["status"].as_str().unwrap_or_default();
        let time = timestamp(&row["created_at"])
            .or_else(|| timestamp(&record["created_at"]))
            .unwrap_or(modified);
        if is_interruption(status)
            || is_interruption(record["status"].as_str().unwrap_or_default())
            || has_interruption_metadata(record)
        {
            if self
                .task
                .as_ref()
                .is_some_and(|task| time >= task.started_at)
            {
                self.task = None;
                self.clock.reset();
                self.compact_round = false;
                self.subagents.clear();
            }
            return;
        }
        if kind == "USER_INPUT" {
            let content = row["content"].as_str().unwrap_or_default();
            if row["source"]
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
            self.subagents.clear();
            let request = tag(content, "USER_REQUEST")
                .unwrap_or_else(|| content.split('<').next().unwrap_or_default());
            self.compact_round = request
                .split_whitespace()
                .next()
                .is_some_and(|word| word.eq_ignore_ascii_case("/compact"));
            let title = preview(request, 40);
            let metadata = tag(content, "ADDITIONAL_METADATA").unwrap_or_default();
            let workspace = ["workspace_path", "cwd", "project_path"]
                .into_iter()
                .filter_map(|key| row[key].as_str())
                .map(str::trim)
                .find(|path| !path.is_empty())
                .or_else(|| {
                    tag(content, "WORKSPACE_PATH")
                        .map(str::trim)
                        .filter(|path| !path.is_empty())
                })
                .or_else(|| metadata_workspace(metadata));
            let project = workspace
                .and_then(workspace_name)
                .or_else(|| {
                    row["project_name"]
                        .as_str()
                        .map(|name| preview(name, 64))
                        .filter(|name| !name.is_empty())
                })
                .or_else(|| {
                    let name = tag(metadata, "WORKSPACE_NAME")
                        .or_else(|| tag(metadata, "PROJECT_NAME"))?;
                    workspace_name(name.trim())
                })
                .or_else(|| mentioned_project(metadata).or_else(|| mentioned_project(request)));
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
                    workspace_path: workspace.map(str::to_owned),
                    ..Default::default()
                }),
            });
            return;
        }
        let Some(task) = self.task.as_mut() else {
            return;
        };
        if task.state == TaskState::Grin {
            return;
        }
        if kind == "SYSTEM_MESSAGE" {
            if row["content"].as_str().is_some_and(|content| {
                content.contains("All your subagents and background tasks have been stopped")
            }) {
                self.subagents.clear();
            }
            for sender in subagent_senders(row) {
                self.subagents.remove(sender);
            }
            return;
        }
        if kind == "GENERIC" && status == "DONE" {
            if let Some(id) = created_subagent(row) {
                self.subagents.insert(id);
            }
        }
        if kind == "CHECKPOINT" {
            update_context(
                task,
                row,
                row["context_window"].as_u64().or(self.last_context_window),
            );
            if self.compact_round && status.eq_ignore_ascii_case("DONE") {
                self.clock.advance(task, TaskState::Grin, time);
                self.compact_round = false;
            }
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
        } else if self.subagents.is_empty()
            && ((kind == "PLANNER_RESPONSE"
                && tools.is_empty()
                && status == "DONE"
                && row["content"]
                    .as_str()
                    .is_some_and(|content| !content.trim().is_empty()))
                || kind == "ERROR_MESSAGE")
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
            if window.is_some() {
                self.last_context_window = window;
            }
            update_context(task, row, window.or(self.last_context_window));
        }
        if let Some(next) = next {
            self.clock.advance(task, next, time);
        }
    }

    fn task(&self) -> Option<Task> {
        self.task.clone()
    }

    fn awaiting_background_work(&self) -> bool {
        !self.subagents.is_empty()
    }
}

fn created_subagent(row: &Value) -> Option<String> {
    let content = row["content"].as_str()?;
    let (_, descriptor) = content.split_once("\nCreated the following subagent:\n")?;
    // This is the descriptor emitted in the tool result. It is followed by explanatory text.
    let metadata = serde_json::Deserializer::from_str(descriptor)
        .into_iter::<Value>()
        .next()?
        .ok()?;
    metadata["conversationId"]
        .as_str()
        .filter(|id| cancellation::is_id(id))
        .map(str::to_owned)
}

fn subagent_senders(row: &Value) -> impl Iterator<Item = &str> {
    row["content"]
        .as_str()
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let header = line.strip_prefix("[Message] ")?.split_once(" content=")?.0;
            header
                .split_whitespace()
                .find_map(|field| field.strip_prefix("sender="))
        })
}

fn update_context(task: &mut Task, row: &Value, window: Option<u64>) {
    if let Some((used, limit)) = row["input_tokens"].as_u64().zip(window) {
        task.context_pct = percent(
            used.saturating_add(row["cache_read_tokens"].as_u64().unwrap_or(0)),
            limit,
        );
    }
}

fn is_interruption(status: &str) -> bool {
    matches!(
        status.trim().to_ascii_uppercase().as_str(),
        "CANCELED" | "CANCELLED" | "ABORTED" | "STOPPED" | "INTERRUPTED" | "PAUSED"
    )
}

fn has_interruption_metadata(value: &Value) -> bool {
    match value {
        Value::Object(fields) => fields.iter().any(|(key, value)| match key.as_str() {
            "termination_reason"
            | "executor_termination_reason"
            | "latest_executor_termination_reason"
            | "stop_reason"
            | "terminationReason"
            | "executorTerminationReason"
            | "latestExecutorTerminationReason"
            | "stopReason" => {
                value.as_str().is_some_and(|reason| {
                    reason
                        .split(|ch: char| !ch.is_ascii_alphabetic())
                        .any(is_interruption)
                }) || (value.is_object() && has_interruption_metadata(value))
            }
            "canceled" | "cancelled" | "aborted" => value.as_bool() == Some(true),
            "content" | "arguments" | "parameters" | "input" | "schema" => false,
            _ => has_interruption_metadata(value),
        }),
        Value::Array(values) => values.iter().any(has_interruption_metadata),
        _ => false,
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

fn metadata_workspace(metadata: &str) -> Option<&str> {
    metadata.lines().find_map(|line| {
        let line = line.trim().trim_start_matches(['-', '*']).trim();
        let candidate = line
            .split_once(':')
            .filter(|(label, _)| {
                matches!(
                    label.trim().to_ascii_lowercase().as_str(),
                    "workspace" | "workspace path" | "workspace_path" | "cwd" | "project path"
                )
            })
            .map_or(line, |(_, path)| path);
        let path = candidate.trim().trim_matches(['`', '"']);
        // Workspace metadata may contain a POSIX-rooted path from WSL on Windows.
        Path::new(path).has_root().then_some(path)
    })
}

fn mentioned_project(text: &str) -> Option<String> {
    text.split("@[")
        .skip(1)
        .find_map(|mention| {
            let (name, _) = mention.split_once(']')?;
            let path = Path::new(name.trim());
            if path.has_root() {
                let directory = if path.extension().is_some() {
                    path.parent()?
                } else {
                    path
                };
                workspace_name(directory.to_str()?)
            } else if let Some((project, _)) = name.split_once('/') {
                (project != "." && project != "..").then(|| preview(project.trim(), 64))
            } else if path.extension().is_none() {
                workspace_name(name.trim())
            } else {
                None
            }
        })
        .filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn delegation_acknowledgement_stays_working_until_the_parent_finishes() {
        let path = Path::new("/test/brain/one/.system_generated/logs/transcript.jsonl");
        let mut session = Antigravity::default();
        let child = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
        let another = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
        let notice = |sender: &str| json!({"type":"SYSTEM_MESSAGE","source":"SYSTEM","content":format!("<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-08T08:03:25Z sender={sender} priority=1 content=result\n</SYSTEM_MESSAGE>")});
        let answer =
            |content: &str| json!({"type":"PLANNER_RESPONSE","status":"DONE","content":content});
        session.record(
            &json!({"type":"USER_INPUT","source":"USER_EXPLICIT","content":"Run in parallel"}),
            path,
            1000,
        );
        session.record(
            &json!({"type":"PLANNER_RESPONSE","status":"DONE","tool_calls":[{"name":"invoke_subagent"},{"name":"invoke_subagent"}]}),
            path,
            2000,
        );
        for id in [child, another] {
            session.record(
                &json!({"type":"GENERIC","status":"DONE","content":format!("Completed At: 2026-12-08T08:02:34Z\n\nCreated the following subagent:\n{{\"conversationId\":\"{id}\"}}\n\nTool usage notes.")}),
                path,
                3000,
            );
        }
        session.record(&answer("Subagents started"), path, 4000);
        assert_eq!(session.task().unwrap().state, TaskState::Work);
        assert!(session.awaiting_background_work());
        session.record(&notice(child), path, 5000);
        session.record(&answer("One result received"), path, 6000);
        assert_eq!(session.task().unwrap().state, TaskState::Work);
        session.record(&notice(another), path, 7000);
        assert_eq!(session.task().unwrap().state, TaskState::Work);
        assert!(!session.awaiting_background_work());
        session.record(&answer("Final answer"), path, 8000);
        assert_eq!(session.task().unwrap().state, TaskState::Grin);
        assert_eq!(session.task().unwrap().started_at, 1000);

        session.record(
            &json!({"type":"USER_INPUT","source":"USER_EXPLICIT","content":"New task"}),
            path,
            9000,
        );
        session.subagents.insert(child.into());
        session.record(&json!({"type":"SYSTEM_MESSAGE","content":"All your subagents and background tasks have been stopped."}), path, 10000);
        assert!(!session.awaiting_background_work());
        assert_eq!(session.task().unwrap().state, TaskState::Work);
    }

    #[test]
    fn only_explicit_compact_finishes_on_checkpoint_and_cancellation_clears_it() {
        let path = Path::new("/test/brain/one/.system_generated/logs/transcript.jsonl");
        let mut session = Antigravity::default();
        let input = |text: &str| json!({"type":"USER_INPUT","source":"USER_EXPLICIT","content":format!("<USER_REQUEST>\n{text}\n</USER_REQUEST>")});
        session.record(&input("normal task"), path, 1000);
        session.record(
            &json!({"type":"PLANNER_RESPONSE","status":"RUNNING","context_window":1000}),
            path,
            2000,
        );
        let checkpoint = json!({"type":"CHECKPOINT","status":"done","source":"SYSTEM","input_tokens":250,"cache_read_tokens":50});
        session.record(&checkpoint, path, 3000);
        let normal = session.task().unwrap();
        assert_eq!(
            (normal.state, normal.context_pct),
            (TaskState::Work, Some(30))
        );
        session.record(&input("  /CoMpAcT \t extra  "), path, 4000);
        session.record(&json!({"type":"SYSTEM_MESSAGE"}), path, 5000);
        session.record(&checkpoint, path, 6000);
        let finished = session.task().unwrap();
        assert_eq!(
            (finished.state, finished.context_pct, finished.duration_sec),
            (TaskState::Grin, Some(30), 2)
        );
        session.record(&input("/compactness"), path, 7000);
        session.record(&checkpoint, path, 8000);
        assert_eq!(session.task().unwrap().state, TaskState::Work);
        session.record(&input("/compact"), path, 9000);
        session.record(
            &json!({"type":"CHECKPOINT","status":"CANCELED"}),
            path,
            10000,
        );
        session.record(&checkpoint, path, 11000);
        assert!(session.task().is_none());
        session.record(&input("new task"), path, 12000);
        session.record(&checkpoint, path, 13000);
        assert_eq!(session.task().unwrap().state, TaskState::Work);
    }

    #[test]
    fn extracts_workspace_paths_and_project_mentions() {
        assert_eq!(
            metadata_workspace("Workspace Path: `/home/user/My Project`\nModel: Gemini"),
            Some("/home/user/My Project")
        );
        assert_eq!(
            metadata_workspace("Current Workspace:\n- /home/user/MoPet"),
            Some("/home/user/MoPet")
        );
        assert_eq!(
            mentioned_project("修复 @[MoPet] 里的动画").as_deref(),
            Some("MoPet")
        );
        assert_eq!(
            mentioned_project("@[/tmp/MoPet/README.md]").as_deref(),
            Some("MoPet")
        );
        assert_eq!(mentioned_project("@[README.md]"), None);

        let mut adapter = Antigravity::default();
        let path = Path::new("/brain/id/.system_generated/logs/transcript.jsonl");
        adapter.record(&serde_json::json!({
            "type": "USER_INPUT", "source": "USER_EXPLICIT",
            "content": "<USER_REQUEST>调整窗口</USER_REQUEST><ADDITIONAL_METADATA>Workspace: /tmp/Project Name</ADDITIONAL_METADATA>"
        }), path, 1);
        let task = adapter.task().unwrap();
        assert_eq!(task.project_name, "Project Name");
        assert_eq!(
            task.window_hint.unwrap().workspace_path.as_deref(),
            Some("/tmp/Project Name")
        );

        #[cfg(windows)]
        {
            assert_eq!(
                metadata_workspace(r"Workspace Path: `C:\Work\MoPet`"),
                Some(r"C:\Work\MoPet")
            );
            assert_eq!(
                mentioned_project(r"@[\\server\projects\MoPet\README.md]").as_deref(),
                Some("MoPet")
            );
            assert_eq!(metadata_workspace(r"Workspace Path: C:MoPet"), None);
        }
    }
}
