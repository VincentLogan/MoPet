use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use serde_json::Value;

use super::AdapterEvent;
use crate::state::{Task, TaskState};

const MAX_LINE: usize = 2 * 1024 * 1024;
const MAX_IDLE_MS: u64 = 30 * 60 * 1000;
const MAX_HISTORY_MS: u64 = 24 * 60 * 60 * 1000;

pub trait LogSession: Default {
    fn record(&mut self, row: &Value, file: &Path, modified: u64);
    fn task(&self) -> Option<Task>;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LogStatus {
    #[default]
    Starting,
    Watching,
    Missing,
    Unavailable,
}

pub struct LogAdapter<S: LogSession> {
    pub root: PathBuf,
    locate: fn(&Path) -> Vec<PathBuf>,
    files: HashMap<PathBuf, Cursor<S>>,
    published: HashMap<String, Task>,
    started: u64,
    pub status: LogStatus,
}

impl<S: LogSession> LogAdapter<S> {
    pub fn new(root: PathBuf, locate: fn(&Path) -> Vec<PathBuf>, started: u64) -> Self {
        Self {
            root,
            locate,
            files: HashMap::new(),
            published: HashMap::new(),
            started,
            status: LogStatus::Starting,
        }
    }

    pub fn poll(
        &mut self,
        now: u64,
        bind: impl FnOnce(&mut [(PathBuf, Task)]),
    ) -> Vec<AdapterEvent> {
        self.status = match fs::read_dir(&self.root) {
            Ok(_) => LogStatus::Watching,
            Err(error) if error.kind() == io::ErrorKind::NotFound => LogStatus::Missing,
            Err(_) => LogStatus::Unavailable,
        };
        let paths = (self.locate)(&self.root)
            .into_iter()
            .collect::<HashSet<_>>();
        self.files.retain(|path, _| paths.contains(path));
        let mut tasks = Vec::new();
        for path in paths {
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let modified = meta.modified().unwrap_or_else(|_| SystemTime::now());
            let modified_ms = epoch_ms(modified);
            if now.saturating_sub(modified_ms) > MAX_HISTORY_MS && !self.files.contains_key(&path) {
                continue;
            }
            let entry = self.files.entry(path.clone()).or_default();
            if entry.read(&path, meta.len(), modified).is_err() {
                self.status = LogStatus::Unavailable;
                continue;
            }
            if let Some(mut task) = entry.session.task() {
                // Always stage an ended turn so it can replace a live task, but only
                // display unread completions from this application run.
                if task.state == TaskState::Grin
                    && (task.updated_at < self.started
                        || !self.published.contains_key(&task.task_id)
                            && now.saturating_sub(task.updated_at) > 15_000)
                {
                    continue;
                }
                // Round timestamps come from records; filesystem modification is
                // used only to decide whether an unfinished log is still fresh.
                if task.updated_at == 0 {
                    task.updated_at = modified_ms;
                }
                tasks.push((path, task));
            }
        }
        bind(&mut tasks);
        let mut current: HashMap<String, Task> = HashMap::new();
        for (path, mut task) in tasks {
            if let Some((hint, previous)) = task
                .window_hint
                .as_mut()
                .zip(self.published.get(&task.task_id))
            {
                if hint.pid.is_none() && task.started_at == previous.started_at {
                    if let Some(previous_hint) = &previous.window_hint {
                        hint.pid = previous_hint
                            .pid
                            .filter(|pid| crate::platform::process_alive(*pid));
                        if hint.pid.is_some() {
                            hint.terminal_mux.clone_from(&previous_hint.terminal_mux);
                        }
                    }
                }
            }
            let modified = self.files[&path]
                .stamp
                .map_or(0, |(_, modified)| epoch_ms(modified));
            let pid = task.window_hint.as_ref().and_then(|hint| hint.pid);
            if task.state != TaskState::Grin
                && now.saturating_sub(modified) > MAX_IDLE_MS
                && !pid.is_some_and(crate::platform::process_alive)
            {
                continue;
            }
            let entry = current
                .entry(task.task_id.clone())
                .or_insert_with(|| task.clone());
            if task.updated_at > entry.updated_at {
                *entry = task;
            }
        }
        let mut events = Vec::new();
        let mut ordered: Vec<_> = current.iter().collect();
        ordered.sort_by_key(|(id, task)| (task.started_at, *id));
        for (id, task) in ordered {
            if self.published.get(id) != Some(task) {
                events.push(AdapterEvent::Upsert(Box::new(task.clone())));
            }
        }
        for id in self.published.keys() {
            if !current.contains_key(id) {
                events.push(AdapterEvent::Remove(id.clone()));
            }
        }
        self.published = current;
        events
    }

    pub fn active_count(&self) -> usize {
        self.published
            .values()
            .filter(|task| task.state != TaskState::Grin)
            .count()
    }
}

#[derive(Default)]
struct Cursor<S> {
    session: S,
    stamp: Option<(u64, SystemTime)>,
    offset: u64,
    anchor: Vec<u8>,
    partial: Vec<u8>,
    skip_line: bool,
}

impl<S: LogSession> Cursor<S> {
    fn read(&mut self, path: &Path, len: u64, modified: SystemTime) -> io::Result<()> {
        if self.stamp == Some((len, modified)) {
            return Ok(());
        }
        let mut file = File::open(path)?;
        let mut same = len >= self.offset;
        if same && !self.anchor.is_empty() {
            let mut anchor = vec![0; self.anchor.len()];
            file.seek(SeekFrom::Start(self.offset - anchor.len() as u64))?;
            same = file.read_exact(&mut anchor).is_ok() && anchor == self.anchor;
        }
        if !same {
            *self = Self::default();
        }
        file.seek(SeekFrom::Start(self.offset))?;
        // Bound this read to the observed length. A concurrent append is handled
        // by the next poll, and an unfinished line is retained in memory.
        let mut reader = BufReader::new((&mut file).take(len.saturating_sub(self.offset)));
        loop {
            let available = reader.fill_buf()?;
            if available.is_empty() {
                break;
            }
            let last = available.iter().position(|&byte| byte == b'\n');
            let count = last.map_or(available.len(), |index| index + 1);
            if !self.skip_line && self.partial.len() + count <= MAX_LINE {
                self.partial.extend_from_slice(&available[..count]);
            } else {
                self.partial.clear();
                self.skip_line = true;
            }
            self.offset += count as u64;
            reader.consume(count);
            if last.is_some() {
                if !self.skip_line {
                    if let Ok(row) = serde_json::from_slice::<Value>(&self.partial) {
                        self.session.record(&row, path, epoch_ms(modified));
                    }
                }
                self.partial.clear();
                self.skip_line = false;
            }
        }
        if self.offset > 0 {
            self.anchor.resize(self.offset.min(1024) as usize, 0);
            file.seek(SeekFrom::Start(self.offset - self.anchor.len() as u64))?;
            file.read_exact(&mut self.anchor)?;
        }
        self.stamp = Some((len, modified));
        Ok(())
    }
}

pub fn epoch_ms(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn timestamp(value: &Value) -> Option<u64> {
    if let Some(number) = value.as_u64() {
        return Some(if number < 10_000_000_000 {
            number.saturating_mul(1000)
        } else {
            number
        });
    }
    let text = value.as_str()?;
    chrono::DateTime::parse_from_rfc3339(text)
        .ok()
        .and_then(|date| date.timestamp_millis().try_into().ok())
}

pub fn root_from(key: &str, home: &Path, suffix: &str) -> PathBuf {
    std::env::var_os(key)
        .filter(|value| !value.is_empty())
        .map_or_else(|| home.join(suffix), PathBuf::from)
}

pub fn preview(text: &str, limit: usize) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(limit)
        .collect()
}

pub fn workspace_name(path: &str) -> Option<String> {
    Path::new(path)
        .file_name()?
        .to_str()
        .map(|part| preview(part, 64))
}

pub fn percent(used: u64, limit: u64) -> Option<u8> {
    (limit > 0).then(|| ((used.min(limit) as u128 * 100) / limit as u128) as u8)
}

#[derive(Default)]
pub struct RoundClock(u64);

impl RoundClock {
    pub fn reset(&mut self) {
        self.0 = 0;
    }

    pub fn advance(&mut self, task: &mut Task, next: TaskState, time: u64) {
        let time = time.max(task.updated_at);
        if task.state == TaskState::Work {
            self.0 = self.0.saturating_add(time - task.updated_at);
        }
        task.duration_sec = self.0 / 1000;
        task.updated_at = time;
        task.state = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        adapters::{antigravity, codex},
        config::Config,
        skins::SkinLibrary,
        state::{now_ms, TaskManager},
    };
    use serde_json::json;
    use std::io::Write;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!("mopet-log-fixture-{nanos}"));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn append_path(&self, path: &str) -> File {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            File::options()
                .append(true)
                .create(true)
                .open(path)
                .unwrap()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn line(file: &mut File, row: Value) {
        writeln!(file, "{row}").unwrap();
    }

    fn only_task(events: Vec<AdapterEvent>) -> Task {
        let mut events = events.into_iter();
        let Some(AdapterEvent::Upsert(task)) = events.next() else {
            panic!("expected a task")
        };
        assert!(events.next().is_none());
        *task
    }

    #[test]
    fn antigravity_ignores_history_and_subagents_and_handles_partial_lines() {
        let root = Fixture::new();
        let t = now_ms();
        let transcript = ".system_generated/logs/transcript.jsonl";
        let mut history = root.append_path(&format!("historical/{transcript}"));
        line(
            &mut history,
            json!({"type":"USER_INPUT","source":"USER_EXPLICIT","created_at":t-8_000,"content":"old"}),
        );
        line(
            &mut history,
            json!({"type":"PLANNER_RESPONSE","status":"DONE","created_at":t-7_000,"content":"done"}),
        );
        let mut child = root.append_path(&format!("child/{transcript}"));
        line(
            &mut child,
            json!({"type":"SYSTEM_MESSAGE","created_at":t-1_000}),
        );
        line(
            &mut child,
            json!({"type":"USER_INPUT","source":"SYSTEM","content":"The following is a <SYSTEM_MESSAGE>"}),
        );
        line(
            &mut child,
            json!({"type":"PLANNER_RESPONSE","status":"RUNNING","created_at":t}),
        );
        let mut adapter =
            LogAdapter::<antigravity::Antigravity>::new(root.0.clone(), antigravity::locate, t);
        assert!(adapter.poll(t, |_| {}).is_empty());

        let mut file = root.append_path(&format!("live/{transcript}"));
        line(
            &mut file,
            json!({"type":"USER_INPUT","source":"USER_EXPLICIT","created_at":t,"cwd":"/tmp/MoPet","content":"<USER_REQUEST>compile example</USER_REQUEST><ADDITIONAL_METADATA>private</ADDITIONAL_METADATA>"}),
        );
        let task = only_task(adapter.poll(t, |_| {}));
        assert_eq!(
            (task.title.as_str(), task.project_name.as_str(), task.state),
            ("compile example", "MoPet", TaskState::Work)
        );

        let wait = json!({"type":"PLANNER_RESPONSE","status":"DONE","created_at":t+1200,"model":"Gemini","input_tokens":100000,"cache_read_tokens":5000,"tool_calls":[{"name":"ask_question","args":{}}]}).to_string();
        write!(&mut file, "{}", &wait[..48]).unwrap();
        assert!(adapter.poll(t + 1200, |_| {}).is_empty());
        writeln!(&mut file, "{}", &wait[48..]).unwrap();
        let task = only_task(adapter.poll(t + 1200, |_| {}));
        assert_eq!(
            (task.state, task.context_pct, task.duration_sec),
            (TaskState::Wait, Some(10), 1)
        );
        line(
            &mut file,
            json!({"type":"PLANNER_RESPONSE","status":"DONE","created_at":t+8000,"content":"done"}),
        );
        let completed = only_task(adapter.poll(t + 8000, |_| {}));
        assert_eq!(
            (completed.state, completed.duration_sec),
            (TaskState::Grin, 1)
        );

        let mut manager = TaskManager::default();
        let config = Config::default();
        let skins = SkinLibrary::default();
        manager.apply(completed.clone(), &config, &skins);
        assert!(manager.dismiss("ag:live"));
        assert!(adapter.poll(t + 8001, |_| {}).is_empty());
        assert!(!manager.apply(completed, &config, &skins));
        line(
            &mut file,
            json!({"type":"USER_INPUT","source":"USER_EXPLICIT","created_at":t+10_000,"content":"another round"}),
        );
        assert!(manager.apply(only_task(adapter.poll(t + 10_000, |_| {})), &config, &skins));
    }

    #[test]
    fn codex_handles_cli_desktop_subagents_and_turn_boundaries() {
        let root = Fixture::new();
        let t = now_ms();
        let mut cli = root.append_path("2026/12/06/rollout-cli.jsonl");
        let mut desktop = root.append_path("2026/12/06/rollout-desktop.jsonl");
        let mut child = root.append_path("2026/12/06/rollout-child.jsonl");
        line(
            &mut desktop,
            json!({"type":"session_meta","payload":{"id":"desktop","source":"vscode","originator":"Codex Desktop","cwd":"/tmp/App"}}),
        );
        line(
            &mut desktop,
            json!({"type":"event_msg","timestamp":t,"payload":{"type":"task_started","turn_id":"d"}}),
        );
        line(
            &mut child,
            json!({"type":"session_meta","payload":{"id":"child","source":{"subagent":{"thread_spawn":{}}}}}),
        );
        line(
            &mut child,
            json!({"type":"event_msg","timestamp":t,"payload":{"type":"task_started"}}),
        );
        let mut adapter = LogAdapter::<codex::Codex>::new(root.0.clone(), codex::locate, t);
        assert_eq!(only_task(adapter.poll(t, |_| {})).source, "desktop");

        line(
            &mut cli,
            json!({"type":"session_meta","payload":{"id":"cli","source":"cli","cwd":"/tmp/MoPet"}}),
        );
        line(
            &mut cli,
            json!({"type":"event_msg","timestamp":t,"payload":{"type":"task_started","turn_id":"1","started_at":t,"model_context_window":10000}}),
        );
        line(
            &mut cli,
            json!({"type":"event_msg","timestamp":t,"payload":{"type":"user_message","message":"A synthetic user step"}}),
        );
        line(
            &mut cli,
            json!({"type":"event_msg","timestamp":t+500,"payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":4200}}}}),
        );
        assert_eq!(
            only_task(adapter.poll(t + 500, |_| {})).context_pct,
            Some(42)
        );
        line(
            &mut cli,
            json!({"type":"event_msg","timestamp":t+1200,"payload":{"type":"exec_approval_request","turn_id":"1"}}),
        );
        let task = only_task(adapter.poll(t + 1200, |_| {}));
        assert_eq!((task.source.as_str(), task.state), ("cli", TaskState::Wait));
        line(
            &mut cli,
            json!({"type":"event_msg","timestamp":t+1800,"payload":{"type":"exec_command_begin","turn_id":"1"}}),
        );
        line(
            &mut cli,
            json!({"type":"event_msg","timestamp":t+2800,"payload":{"type":"task_complete","turn_id":"1"}}),
        );
        line(
            &mut cli,
            json!({"type":"token_usage_record","timestamp":t+3000,"payload":{"turn_id":"1","usage":{"input_tokens":9000}}}),
        );
        let task = only_task(adapter.poll(t + 3000, |_| {}));
        assert_eq!(task.context_pct, Some(90));
        assert_eq!((task.state, task.duration_sec), (TaskState::Grin, 2));
        let mut manager = TaskManager::default();
        let config = Config::default();
        let skins = SkinLibrary::default();
        manager.apply(task.clone(), &config, &skins);
        assert!(manager.dismiss("codex:cli"));
        assert!(!manager.apply(task, &config, &skins));
        assert!(adapter.poll(t + 4000, |_| {}).is_empty());
        line(
            &mut cli,
            json!({"type":"event_msg","timestamp":t+5000,"payload":{"type":"task_started","turn_id":"2"}}),
        );
        assert!(manager.apply(only_task(adapter.poll(t + 5000, |_| {})), &config, &skins));
    }
}
