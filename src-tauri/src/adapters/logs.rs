use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use serde_json::Value;

use super::zstd_frames;
use super::AdapterEvent;
use crate::state::{Task, TaskState};

const MAX_LINE: usize = 2 * 1024 * 1024;
const MAX_IDLE_MS: u64 = 30 * 60 * 1000;
const MAX_HISTORY_MS: u64 = 24 * 60 * 60 * 1000;

pub trait LogSession: Default {
    fn record(&mut self, row: &Value, file: &Path, modified: u64);
    fn task(&self) -> Option<Task>;
    fn tick(&mut self, _now: u64) {}
    fn awaiting_background_work(&self) -> bool {
        false
    }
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

type TaskFilter = Box<dyn FnMut(&mut Vec<(PathBuf, Task)>, u64) + Send>;

pub struct LogAdapter<S: LogSession> {
    roots: Vec<(PathBuf, bool)>,
    locate: fn(&Path) -> Vec<PathBuf>,
    files: HashMap<PathBuf, Cursor<S>>,
    published: HashMap<String, Task>,
    started: u64,
    work_idle_ms: Option<u64>,
    filter: Option<TaskFilter>,
    pub status: LogStatus,
}

impl<S: LogSession> LogAdapter<S> {
    pub fn new(root: PathBuf, locate: fn(&Path) -> Vec<PathBuf>, started: u64) -> Self {
        Self {
            roots: vec![(root, false)],
            locate,
            files: HashMap::new(),
            published: HashMap::new(),
            started,
            work_idle_ms: None,
            filter: None,
            status: LogStatus::Starting,
        }
    }

    pub fn with_root(mut self, root: PathBuf, cli: bool) -> Self {
        self.roots.push((root, cli));
        self
    }

    pub fn with_work_idle_ms(mut self, timeout: u64) -> Self {
        self.work_idle_ms = Some(timeout);
        self
    }

    pub fn with_task_filter(
        mut self,
        filter: impl FnMut(&mut Vec<(PathBuf, Task)>, u64) + Send + 'static,
    ) -> Self {
        self.filter = Some(Box::new(filter));
        self
    }

    pub fn poll(
        &mut self,
        now: u64,
        bind: impl FnOnce(&mut [(PathBuf, Task)]),
    ) -> Vec<AdapterEvent> {
        self.status = LogStatus::Missing;
        let mut paths = HashMap::new();
        for (root, cli) in &self.roots {
            match fs::read_dir(root) {
                Ok(_) => {
                    if self.status == LogStatus::Missing {
                        self.status = LogStatus::Watching;
                    }
                    paths.extend((self.locate)(root).into_iter().map(|path| (path, *cli)));
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                Err(_) => self.status = LogStatus::Unavailable,
            }
        }
        self.files.retain(|path, _| paths.contains_key(path));
        let mut tasks = Vec::new();
        for (path, cli) in paths {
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
            if entry.read(&path, &meta, modified).is_err() {
                self.status = LogStatus::Unavailable;
                continue;
            }
            entry.session.tick(now);
            if let Some(mut task) = entry.session.task() {
                if cli {
                    task.source = "cli".into();
                }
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
        if let Some(filter) = &mut self.filter {
            filter(&mut tasks, now);
        }
        bind(&mut tasks);
        let mut current: HashMap<String, Task> = HashMap::new();
        for (path, mut task) in tasks {
            if let Some((hint, previous)) = task
                .window_hint
                .as_mut()
                .zip(self.published.get(&task.task_id))
            {
                if hint.pid.is_none()
                    && (task.source == previous.source
                        || (hint.detect_cli && previous.source == "cli"))
                    && task.started_at == previous.started_at
                {
                    if let Some(previous_hint) = &previous.window_hint {
                        hint.pid = previous_hint
                            .pid
                            .filter(|pid| crate::platform::process_alive(*pid));
                        if hint.pid.is_some() {
                            hint.terminal_mux.clone_from(&previous_hint.terminal_mux);
                            task.source.clone_from(&previous.source);
                        }
                    }
                }
            }
            let cursor = &self.files[&path];
            let modified = cursor.stamp.map_or(0, |(_, modified)| epoch_ms(modified));
            let pid = task.window_hint.as_ref().and_then(|hint| hint.pid);
            let idle_limit =
                if task.state == TaskState::Work && !cursor.session.awaiting_background_work() {
                    self.work_idle_ms.unwrap_or(MAX_IDLE_MS)
                } else {
                    MAX_IDLE_MS
                };
            if task.state == TaskState::Work
                && now.saturating_sub(modified) >= idle_limit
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
    #[cfg(unix)]
    file_id: Option<(u64, u64)>,
    offset: u64,
    anchor: Vec<u8>,
    partial: Vec<u8>,
    skip_line: bool,
}

impl<S: LogSession> Cursor<S> {
    fn read(
        &mut self,
        path: &Path,
        metadata: &fs::Metadata,
        modified: SystemTime,
    ) -> io::Result<()> {
        let len = metadata.len();
        #[cfg(unix)]
        let (same_file, file_id) = {
            use std::os::unix::fs::MetadataExt;
            let id = Some((metadata.dev(), metadata.ino()));
            (self.file_id == id, id)
        };
        #[cfg(not(unix))]
        let same_file = true;
        if same_file && self.stamp == Some((len, modified)) {
            return Ok(());
        }
        let mut file = File::open(path)?;
        // With changed metadata and the same fully-consumed size, an in-place
        // rewrite can leave the final anchor untouched. Replay this file.
        let mut same =
            same_file && len >= self.offset && !(len == self.offset && self.stamp.is_some());
        if same && !self.anchor.is_empty() {
            let mut anchor = vec![0; self.anchor.len()];
            file.seek(SeekFrom::Start(self.offset - anchor.len() as u64))?;
            same = file.read_exact(&mut anchor).is_ok() && anchor == self.anchor;
        }
        if !same {
            *self = Self::default();
        }
        #[cfg(unix)]
        {
            self.file_id = file_id;
        }
        file.seek(SeekFrom::Start(self.offset))?;
        let time = epoch_ms(modified);
        if path.extension().is_some_and(|ext| ext == "zstd") {
            let mut reader = BufReader::new(&mut file);
            while let Some((next, lines)) = zstd_frames::read(&mut reader, self.offset, len)? {
                self.lines(path, time, lines.as_slice())?;
                self.offset = next;
            }
        } else {
            // Bound this read to the observed length. A concurrent append is handled next poll.
            let mut reader = BufReader::new((&mut file).take(len.saturating_sub(self.offset)));
            self.offset += self.lines(path, time, &mut reader)?;
        }
        if self.offset > 0 {
            self.anchor.resize(self.offset.min(1024) as usize, 0);
            file.seek(SeekFrom::Start(self.offset - self.anchor.len() as u64))?;
            file.read_exact(&mut self.anchor)?;
        }
        self.stamp = Some((len, modified));
        Ok(())
    }

    fn lines(&mut self, path: &Path, time: u64, mut reader: impl BufRead) -> io::Result<u64> {
        let mut consumed = 0;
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
            consumed += count as u64;
            reader.consume(count);
            if last.is_some() {
                if !self.skip_line {
                    if let Ok(row) = serde_json::from_slice::<Value>(&self.partial) {
                        self.session.record(&row, path, time);
                    }
                }
                self.partial.clear();
                self.skip_line = false;
            }
        }
        Ok(consumed)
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

pub fn client_root(
    override_key: &str,
    config_key: &str,
    home: &Path,
    config_dir: &str,
    suffix: &str,
) -> PathBuf {
    root_from(
        override_key,
        &root_from(config_key, home, config_dir),
        suffix,
    )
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
        adapters::{antigravity, claude, codex, deepseek},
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
    fn antigravity_cli_is_read_even_if_the_desktop_directory_is_missing() {
        let root = Fixture::new();
        let t = now_ms();
        let mut file = root.append_path("cli/terminal/.system_generated/logs/transcript.jsonl");
        line(
            &mut file,
            json!({"type":"USER_INPUT","source":"USER_EXPLICIT","created_at":t,"content":"<USER_REQUEST>terminal input</USER_REQUEST>"}),
        );
        let mut adapter = LogAdapter::<antigravity::Antigravity>::new(
            root.0.join("desktop"),
            antigravity::locate,
            t,
        )
        .with_root(root.0.join("cli"), true);
        let task = only_task(adapter.poll(t, |_| {}));
        assert_eq!(adapter.status, LogStatus::Watching);
        assert_eq!(
            (task.source.as_str(), task.title.as_str(), task.state),
            ("cli", "terminal input", TaskState::Work)
        );
        line(
            &mut file,
            json!({"type":"PLANNER_RESPONSE","created_at":t+2000,"status":"DONE","content":"finished"}),
        );
        assert_eq!(
            only_task(adapter.poll(t + 5200, |_| {})).state,
            TaskState::Grin
        );
    }

    #[test]
    fn antigravity_interruptions_remove_the_turn_and_allow_a_new_user_input() {
        let root = Fixture::new();
        let t = now_ms();
        let mut file = root.append_path("a/.system_generated/logs/transcript.jsonl");
        let mut adapter =
            LogAdapter::<antigravity::Antigravity>::new(root.0.clone(), antigravity::locate, t);
        for (step, mut cancellation) in [
            json!({"type":"GENERIC","status":"Canceled"}),
            json!({"type":"USER_INPUT","status":"CANCELLED"}),
            json!({"type":"TOOL_RESPONSE","status":"ABORTED"}),
            json!({"type":"PLANNER_RESPONSE","status":"STOPPED"}),
            json!({"type":"TOOL_RESULT","status":"INTERRUPTED"}),
            json!({"type":"GENERIC","status":"PAUSED"}),
            json!({"type":"PLANNER_RESPONSE","status":"DONE","content":"text","metadata":{"stop_reason":"EXECUTOR_USER_INTERRUPTED"}}),
            json!({"type":"GENERIC","metadata":{"executor":{"cancelled":true}}}),
        ].into_iter().enumerate() {
            let time = t + (step as u64 * 1000);
            line(&mut file, json!({"type":"USER_INPUT","source":"USER_EXPLICIT","created_at":time,"content":"start"}));
            assert_eq!(only_task(adapter.poll(time, |_| {})).state, TaskState::Work);
            cancellation["created_at"] = json!(time + 1);
            line(&mut file, json!({"step": cancellation}));
            assert!(matches!(adapter.poll(time + 1, |_| {}).as_slice(), [AdapterEvent::Remove(id)] if id == "ag:a"));
            line(&mut file, json!({"type":"PLANNER_RESPONSE","created_at":time+2,"status":"DONE","content":"late"}));
            assert!(adapter.poll(time + 2, |_| {}).is_empty());
        }
    }

    #[test]
    fn antigravity_short_idle_limit_preserves_waiting_and_live_cli_work() {
        let root = Fixture::new();
        let t = now_ms();
        for id in ["idle", "waiting", "cli"] {
            let mut file =
                root.append_path(&format!("{id}/.system_generated/logs/transcript.jsonl"));
            line(
                &mut file,
                json!({"type":"USER_INPUT","created_at":t,"content":"start"}),
            );
            if id == "waiting" {
                line(
                    &mut file,
                    json!({"type":"PLANNER_RESPONSE","status":"WAITING","created_at":t}),
                );
            }
        }
        let mut adapter =
            LogAdapter::<antigravity::Antigravity>::new(root.0.clone(), antigravity::locate, t)
                .with_work_idle_ms(180_000);
        let bind = |tasks: &mut [(PathBuf, Task)]| {
            for (_, task) in tasks
                .iter_mut()
                .filter(|(_, task)| task.task_id == "ag:cli")
            {
                task.source = "cli".into();
                task.window_hint.as_mut().unwrap().pid = Some(std::process::id());
            }
        };
        assert_eq!(adapter.poll(t, bind).len(), 3);
        assert!(
            matches!(adapter.poll(t + 181_000, bind).as_slice(), [AdapterEvent::Remove(id)] if id == "ag:idle")
        );
        assert_eq!(adapter.active_count(), 2);
    }

    #[test]
    fn codex_tui_reads_response_item_input_without_treating_context_as_a_prompt() {
        let root = Fixture::new();
        let t = now_ms();
        let mut file = root.append_path("2026/12/07/rollout-cli.jsonl");
        line(
            &mut file,
            json!({"type":"session_meta","payload":{"id":"terminal","source":"vscode","originator":"codex-tui","cwd":"/tmp/Example"}}),
        );
        let user = |time, text| json!({"type":"response_item","timestamp":time,"payload":{"type":"message","role":"user","content":[{"type":"input_text","text":text}]}});
        line(
            &mut file,
            user(
                t,
                "<environment_context>private work dir</environment_context>",
            ),
        );
        let mut adapter = LogAdapter::<codex::Codex>::new(root.0.clone(), codex::locate, t);
        assert!(adapter.poll(t, |_| {}).is_empty());
        line(&mut file, user(t + 100, "Check the terminal"));
        let task = only_task(adapter.poll(t + 100, |_| {}));
        assert_eq!(
            (task.source.as_str(), task.title.as_str(), task.state),
            ("cli", "Check the terminal", TaskState::Work)
        );
        line(
            &mut file,
            json!({"type":"event_msg","timestamp":t+150,"payload":{"type":"task_started","turn_id":"first"}}),
        );
        assert!(adapter.poll(t + 150, |_| {}).is_empty());
        line(
            &mut file,
            user(t + 200, "# AGENTS.md instructions for /tmp/Example"),
        );
        assert!(adapter.poll(t + 200, |_| {}).is_empty());
        line(
            &mut file,
            json!({"type":"event_msg","timestamp":t+1800,"payload":{"type":"task_complete","turn_id":"first"}}),
        );
        let task = only_task(adapter.poll(t + 1800, |_| {}));
        assert_eq!(
            (task.started_at, task.title.as_str(), task.state),
            (t + 100, "Check the terminal", TaskState::Grin)
        );
    }

    #[test]
    fn claude_reads_only_primary_human_rounds_and_waits_for_matching_results() {
        let root = Fixture::new();
        let t = now_ms();
        let user = |time, text| json!({"type":"user","timestamp":time,"message":{"content":text}});
        let assistant = |time, stop: Value, blocks: Value| json!({"type":"assistant","timestamp":time,"message":{"content":blocks,"stop_reason":stop,"model":"claude-sonnet-1m","usage":{"input_tokens":250000,"cache_read_input_tokens":200000,"cache_creation_input_tokens":50000}}});
        let mut old = root.append_path("-home-project/old.jsonl");
        line(&mut old, user(t - 2000, "History"));
        line(&mut old, assistant(t - 1000, json!("end_turn"), json!([])));
        for path in [
            "-home-project/agent-old.jsonl",
            "-home-project/session/subagents/extra.jsonl",
            "subagents/direct.jsonl",
        ] {
            line(&mut root.append_path(path), user(t, "Child"));
        }
        let name = "-home-project/main.jsonl";
        let mut transcript = root.append_path(name);
        for key in ["isSidechain", "isMeta", "isSynthetic"] {
            let mut record = user(t, "Synthetic input");
            record[key] = Value::Bool(true);
            line(&mut transcript, record);
        }
        line(
            &mut transcript,
            user(t, "<local-command-caveat>synthetic</local-command-caveat>"),
        );
        let mut adapter = LogAdapter::<claude::Claude>::new(root.0.clone(), claude::locate, t);
        assert!(adapter.poll(t, |_| {}).is_empty());
        line(
            &mut transcript,
            json!({"type":"user","timestamp":t,"cwd":"/tmp/Test Project","sessionId":"main","message":{"content":[{"type":"text","text":"Outline the demo"}]}}),
        );
        let task = only_task(adapter.poll(t, |_| {}));
        assert_eq!(
            (
                task.task_id.as_str(),
                task.source.as_str(),
                task.title.as_str(),
                task.project_name.as_str()
            ),
            ("claude:main", "cli", "Outline the demo", "Test Project")
        );

        let wait = assistant(
            t + 1500,
            json!("tool_use"),
            json!([
                {"type":"tool_use","name":"AskUserQuestion","id":"question"},
                {"type":"tool_use","name":"ExitPlanMode","id":"plan"}
            ]),
        )
        .to_string();
        write!(transcript, "{}", &wait[..40]).unwrap();
        assert!(adapter.poll(t + 1500, |_| {}).is_empty());
        writeln!(transcript, "{}", &wait[40..]).unwrap();
        let task = only_task(adapter.poll(t + 1500, |_| {}));
        assert_eq!(
            (task.state, task.context_pct, task.duration_sec),
            (TaskState::Wait, Some(50), 1)
        );
        line(
            &mut transcript,
            assistant(t + 1650, json!("end_turn"), json!([])),
        );
        for id in ["question", "unrelated"] {
            line(
                &mut transcript,
                json!({"type":"user","timestamp":t+1750,"message":{"content":[{"type":"tool_result","tool_use_id":id}]}}),
            );
        }
        assert!(adapter.poll(t + 1750, |_| {}).is_empty());
        line(
            &mut transcript,
            json!({"type":"user","timestamp":t+2200,"message":{"content":[{"type":"tool_result","tool_use_id":"plan"}]}}),
        );
        assert_eq!(
            only_task(adapter.poll(t + 2200, |_| {})).state,
            TaskState::Work
        );
        line(
            &mut transcript,
            json!({"type":"system","timestamp":t+3250,"subtype":"turn_duration"}),
        );
        let task = only_task(adapter.poll(t + 3250, |_| {}));
        assert_eq!((task.state, task.duration_sec), (TaskState::Grin, 2));
        let mut manager = TaskManager::default();
        let config = Config::default();
        let skins = SkinLibrary::default();
        manager.apply(task.clone(), &config, &skins);
        assert!(manager.dismiss("claude:main"));
        assert!(!manager.apply(task, &config, &skins));
        assert!(adapter.poll(t + 3300, |_| {}).is_empty());

        line(&mut transcript, user(t + 4200, "Second round"));
        let task = only_task(adapter.poll(t + 4200, |_| {}));
        assert_eq!(task.started_at, t + 4200);
        assert!(manager.apply(task, &config, &skins));
        line(
            &mut transcript,
            json!({"type":"system","subtype":"permission_prompt","toolUseId":"run","timestamp":t+5100,"entrypoint":"claude-desktop"}),
        );
        let task = only_task(adapter.poll(t + 5100, |_| {}));
        assert_eq!(
            (task.state, task.source.as_str()),
            (TaskState::Wait, "desktop")
        );
        line(
            &mut transcript,
            json!({"type":"system","subtype":"permission_resolved","toolUseId":"run","timestamp":t+7100}),
        );
        assert_eq!(
            only_task(adapter.poll(t + 7100, |_| {})).state,
            TaskState::Work
        );
        line(
            &mut transcript,
            json!({"type":"assistant","timestamp":t+8100,"message":{"stop_reason":"max_tokens","context_window":100000,"usage":{"input_tokens":25000,"cache_read_input_tokens":25000}}}),
        );
        let task = only_task(adapter.poll(t + 8100, |_| {}));
        assert_eq!(
            (task.state, task.context_pct, task.duration_sec),
            (TaskState::Grin, Some(50), 1)
        );
    }

    fn dsh_frame(rows: &[Value]) -> Vec<u8> {
        let mut data = Vec::new();
        for row in rows {
            writeln!(data, "{row}").unwrap();
        }
        zstd_frames::fixture_frame(&data)
    }

    #[test]
    fn compressed_dsh_commits_only_verified_frames_and_recovers_a_rewritten_tail() {
        let root = Fixture::new();
        let t = now_ms();
        let name = "--project--/abc/session.v3.jsonl.zstd";
        let path = root.0.join(name);
        let mut file = root.append_path(name);
        let event = |kind, time, data| json!({"type":kind,"time":time,"data":data});
        let header = json!({"type":"session","version":3,"id":"abc","cwd":"/tmp/DSH Project","createdAt":t,"isSeeded":false,"delegationDepth":0});
        file.write_all(&dsh_frame(&[header])).unwrap();
        let mut adapter =
            LogAdapter::<deepseek::DeepSeek>::new(root.0.clone(), deepseek::locate, t);
        assert!(adapter.poll(t, |_| {}).is_empty());
        file.write_all(&dsh_frame(&[
            event("turn/start",t,json!({"turn":1})),
            event("user/message",t+100,json!({"role":"user","source":{"kind":"user"},"content":[{"type":"text","text":"Check a task"}]})),
        ])).unwrap();
        let task = only_task(adapter.poll(t + 100, |_| {}));
        assert_eq!(
            (
                task.task_id.as_str(),
                task.started_at,
                task.title.as_str(),
                task.project_name.as_str()
            ),
            ("dsh:abc", t, "Check a task", "DSH Project")
        );

        let asking = dsh_frame(&[event(
            "approval/asked",
            t + 1300,
            json!({"id":"request","toolName":"read"}),
        )]);
        file.write_all(&asking[..asking.len() - 2]).unwrap();
        assert!(adapter.poll(t + 1300, |_| {}).is_empty());
        file.write_all(&asking[asking.len() - 2..]).unwrap();
        assert_eq!(
            only_task(adapter.poll(t + 1300, |_| {})).state,
            TaskState::Wait
        );
        file.write_all(&dsh_frame(&[event(
            "approval/decided",
            t + 3700,
            json!({"id":"request","outcome":"granted"}),
        )]))
        .unwrap();
        assert_eq!(
            only_task(adapter.poll(t + 3700, |_| {})).state,
            TaskState::Work
        );
        file.write_all(&dsh_frame(&[
            event("assistant/message",t+4100,json!({"contextWindow":100000,"usage":{"inputTokens":10000,"cacheReadTokens":40000,"cacheWriteTokens":10000},"message":{"content":[{"type":"tool-call","name":"ask_user_question"}]}})),
            event("tool/call",t+4300,json!({"callId":"question","name":"ask_user_question"})),
        ])).unwrap();
        let task = only_task(adapter.poll(t + 4300, |_| {}));
        assert_eq!((task.state, task.context_pct), (TaskState::Wait, Some(60)));
        file.write_all(&dsh_frame(&[event(
            "tool/result",
            t + 6500,
            json!({"message":{"role":"tool","toolCallId":"question"}}),
        )]))
        .unwrap();
        assert_eq!(
            only_task(adapter.poll(t + 6500, |_| {})).state,
            TaskState::Work
        );

        let good_end = dsh_frame(&[event(
            "turn/end",
            t + 7600,
            json!({"turn":1,"reason":{"kind":"completed"}}),
        )]);
        let offset = file.metadata().unwrap().len();
        let mut bad_end = good_end.clone();
        *bad_end.last_mut().unwrap() ^= 1;
        file.write_all(&bad_end).unwrap();
        assert!(adapter.poll(t + 7600, |_| {}).is_empty());
        let bad_modified = file.metadata().unwrap().modified().unwrap();
        // The append-only handle cannot truncate the file on Windows.
        drop(file);
        let mut file = File::options().write(true).open(&path).unwrap();
        file.set_len(offset).unwrap();
        file.seek(SeekFrom::Start(offset)).unwrap();
        file.write_all(&good_end).unwrap();
        // Both frames have the same length, so make the rewrite observable to the adapter.
        file.set_modified(bad_modified + std::time::Duration::from_secs(1))
            .unwrap();
        drop(file);
        let task = only_task(adapter.poll(t + 7600, |_| {}));
        assert_eq!(
            (task.state, task.duration_sec, task.context_pct),
            (TaskState::Grin, 3, Some(60))
        );
        let mut manager = TaskManager::default();
        let config = Config::default();
        let skins = SkinLibrary::default();
        manager.apply(task.clone(), &config, &skins);
        assert!(manager.dismiss("dsh:abc"));
        assert!(!manager.apply(task, &config, &skins));
        assert!(adapter.poll(t + 7800, |_| {}).is_empty());

        // A replacement inode and shorter byte stream both need a fresh decoder/cursor.
        let replacement = root.0.join("replacement.tmp");
        fs::write(
            &replacement,
            dsh_frame(&[
                event("turn/start", t + 8000, json!({"turn":2,"sessionId":"abc"})),
                event("user/message", t + 8050, json!({"text":"Fresh round"})),
            ]),
        )
        .unwrap();
        fs::rename(replacement, path).unwrap();
        let task = only_task(adapter.poll(t + 8050, |_| {}));
        assert_eq!(
            (task.started_at, task.state, task.title.as_str()),
            (t + 8000, TaskState::Work, "Fresh round")
        );
        assert!(manager.apply(task, &config, &skins));
    }

    #[test]
    fn plain_dsh_selects_newest_generation_and_ignores_inherited_and_subagent_records() {
        let root = Fixture::new();
        let t = now_ms();
        let event = |kind, time, data| json!({"type":kind,"time":time,"data":data});
        let mut old = root.append_path("projects/main/session.v1.jsonl");
        line(
            &mut old,
            event("user/message", t, json!({"text":"Old generation"})),
        );
        let mut child = root.append_path("projects/child/session.jsonl");
        line(
            &mut child,
            json!({"type":"session","id":"child","parentSession":"main","origin":"subagent","delegationDepth":1}),
        );
        line(
            &mut child,
            event("user/message", t, json!({"text":"child"})),
        );
        let mut current = root.append_path("projects/main/session.v4.jsonl");
        line(
            &mut current,
            json!({"type":"session","id":"main","isSeeded":true,"parentSession":"old","source":"web"}),
        );
        line(
            &mut current,
            event("user/message", t, json!({"text":"Inherited"})),
        );
        line(
            &mut current,
            event("session/end-seed", t, json!({"inherited":true})),
        );
        line(
            &mut current,
            event(
                "user/message",
                t,
                json!({"text":"Synthetic event","source":{"kind":"notice"}}),
            ),
        );
        line(
            &mut current,
            event(
                "user/message",
                t,
                json!({"text":"Subagent event","isSubagent":true}),
            ),
        );
        let mut adapter =
            LogAdapter::<deepseek::DeepSeek>::new(root.0.clone(), deepseek::locate, t);
        assert!(adapter.poll(t, |_| {}).is_empty());
        line(
            &mut current,
            event(
                "user/message",
                t + 500,
                json!({"text":"One real input","workspacePath":"/tmp/R005"}),
            ),
        );
        let task = only_task(adapter.poll(t + 500, |_| {}));
        assert_eq!(
            (
                task.task_id.as_str(),
                task.source.as_str(),
                task.project_name.as_str()
            ),
            ("dsh:main", "desktop", "R005")
        );
        line(
            &mut current,
            event(
                "approval/asked",
                t + 750,
                json!({"id":"child-ask","parentSessionId":"forked"}),
            ),
        );
        assert!(adapter.poll(t + 750, |_| {}).is_empty());
        line(
            &mut current,
            event(
                "assistant/message",
                t + 2000,
                json!({"final":true,"message":{"content":[{"type":"tool-call"}]}}),
            ),
        );
        assert!(adapter.poll(t + 2000, |_| {}).is_empty());
        line(
            &mut current,
            event(
                "assistant/message",
                t + 2500,
                json!({"final":true,"usage":{"prompt_tokens":64000,"prompt_cache_hit_tokens":32000}}),
            ),
        );
        let task = only_task(adapter.poll(t + 2500, |_| {}));
        assert_eq!((task.state, task.context_pct), (TaskState::Grin, Some(50)));
        let mut restarted =
            LogAdapter::<deepseek::DeepSeek>::new(root.0.clone(), deepseek::locate, t + 2600);
        assert!(restarted.poll(t + 2600, |_| {}).is_empty());

        let mut late_metadata = root.append_path("projects/late/session.jsonl");
        line(
            &mut late_metadata,
            event("turn/start", t + 3000, json!({"turn":8,"sessionId":"late"})),
        );
        line(
            &mut late_metadata,
            event(
                "user/message",
                t + 3300,
                json!({"turn":8,"text":"Later metadata","cwd":"/tmp/Other Project","entrypoint":"cli"}),
            ),
        );
        let task = only_task(restarted.poll(t + 3300, |_| {}));
        assert_eq!(
            (
                task.task_id.as_str(),
                task.source.as_str(),
                task.project_name.as_str(),
                task.started_at
            ),
            ("dsh:late", "cli", "Other Project", t + 3000)
        );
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

        let wait = json!({"type":"PLANNER_RESPONSE","status":"DONE","created_at":t+1200,"model":"Gemini","max_context_tokens":1050000,"input_tokens":100000,"cache_read_tokens":5000,"tool_calls":[{"name":"ask_question","args":{}}]}).to_string();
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
        let resumed = only_task(adapter.poll(t + 8000, |_| {}));
        assert_eq!(resumed.state, TaskState::Work);
        let completed = only_task(adapter.poll(t + 11200, |_| {}));
        assert_eq!(
            (completed.state, completed.duration_sec),
            (TaskState::Grin, 1)
        );

        assert_eq!(adapter.active_count(), 0);
        line(
            &mut file,
            json!({"type":"GENERIC","status":"DONE","created_at":t+11500}),
        );
        assert!(adapter.poll(t + 11500, |_| {}).is_empty());
        assert_eq!(adapter.active_count(), 0);
        assert_eq!(adapter.published["ag:live"], completed);
        let mut manager = TaskManager::default();
        let config = Config::default();
        let skins = SkinLibrary::default();
        manager.apply(completed.clone(), &config, &skins);
        assert!(manager.dismiss("ag:live"));
        assert!(adapter.poll(t + 11501, |_| {}).is_empty());
        assert!(!manager.apply(completed, &config, &skins));
        line(
            &mut file,
            json!({"type":"USER_INPUT","source":"USER_EXPLICIT","created_at":t+12_000,"content":"another round"}),
        );
        assert!(manager.apply(only_task(adapter.poll(t + 12_000, |_| {})), &config, &skins));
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
