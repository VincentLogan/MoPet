use std::{
    collections::HashMap,
    fs::File,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};

use chrono::{DateTime, Datelike, Local, NaiveDateTime, TimeZone};

use crate::state::Task;

const TAIL_BYTES: u64 = 512 * 1024;
const HISTORY_MS: u64 = 24 * 60 * 60 * 1000;
const CLOCK_SKEW_MS: i64 = 60_000;

pub(super) struct CancellationLog {
    paths: Vec<PathBuf>,
    stamps: HashMap<PathBuf, Stamp>,
    cancelled: HashMap<String, u64>,
}

impl CancellationLog {
    pub(super) fn new(paths: Vec<PathBuf>) -> Self {
        Self {
            paths,
            stamps: HashMap::new(),
            cancelled: HashMap::new(),
        }
    }

    pub(super) fn remove_cancelled(&mut self, tasks: &mut Vec<(PathBuf, Task)>, now: u64) {
        if tasks.is_empty() {
            return;
        }
        self.read();
        self.cancelled
            .retain(|_, time| now.saturating_sub(*time) <= HISTORY_MS);
        tasks.retain(|(_, task)| {
            task.source == "cli"
                || task
                    .task_id
                    .strip_prefix("ag:")
                    .and_then(|id| self.cancelled.get(&id.to_ascii_lowercase()))
                    .is_none_or(|&time| time < task.started_at)
        });
    }

    fn read(&mut self) {
        for path in &self.paths {
            if let Some((stamp, events)) = read_events(path, self.stamps.get(path).copied()) {
                self.stamps.insert(path.clone(), stamp);
                for (id, at) in events {
                    let time = self.cancelled.entry(id).or_default();
                    *time = (*time).max(at);
                }
            }
        }
    }
}

type Stamp = (u64, SystemTime);
type Cancellation = (String, u64);

fn read_events(path: &Path, previous: Option<Stamp>) -> Option<(Stamp, Vec<Cancellation>)> {
    let mut file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    let stamp = (metadata.len(), metadata.modified().ok()?);
    if !metadata.is_file() || previous == Some(stamp) {
        return None;
    }
    let start = stamp.0.saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start.saturating_sub(1))).ok()?;
    let mut reader = BufReader::new(file.take(stamp.0 - start.saturating_sub(1)));
    let mut line = Vec::new();
    if start > 0 {
        reader.read_until(b'\n', &mut line).ok()?;
    }
    let modified = DateTime::<Local>::from(stamp.1);
    let mut events = Vec::new();
    loop {
        line.clear();
        reader.read_until(b'\n', &mut line).ok()?;
        if line.last() != Some(&b'\n') {
            break;
        }
        if let Ok(line) = std::str::from_utf8(&line) {
            if let Some(event) = parse(line, modified) {
                events.push(event);
            }
        }
    }
    Some((stamp, events))
}

// The desktop writes user stops to its language-server log, even when the transcript is silent.
fn parse(line: &str, modified: DateTime<Local>) -> Option<Cancellation> {
    let (header, message) = line.split_once("] ")?;
    let (rpc, args) = message.split_once(" requested:")?;
    if !matches!(
        rpc,
        "CancelCascadeInvocation" | "CancelCascade" | "CancelCascadeSteps"
    ) {
        return None;
    }
    let id = args
        .split_whitespace()
        .find_map(|field| field.strip_prefix("cascade_id="))?;
    let id = id.trim_matches('"');
    if !is_id(id) {
        return None;
    }
    let header = header
        .rsplit_once("google.Init: ")
        .map_or(header, |(_, log)| log);
    let mut fields = header.split_whitespace();
    let month_day = fields.next()?.strip_prefix(['I', 'W', 'E', 'F'])?;
    let time = fields.next()?;
    fields.next()?.parse::<u32>().ok()?;
    let (_, line_number) = fields.next()?.rsplit_once(".go:")?;
    line_number.parse::<u32>().ok()?;

    // Go's log prefix uses local time and omits the year. The file timestamp also
    // disambiguates the previous year when a log is read across New Year's Eve.
    // Go and the filesystem can sample different realtime clocks on Linux.
    let latest = modified.timestamp_millis().saturating_add(CLOCK_SKEW_MS);
    let timestamp = [modified.year() + 1, modified.year(), modified.year() - 1]
        .into_iter()
        .find_map(|year| {
            let naive = NaiveDateTime::parse_from_str(
                &format!("{year}{month_day} {time}"),
                "%Y%m%d %H:%M:%S%.f",
            )
            .ok()?;
            let local = Local.from_local_datetime(&naive);
            [local.latest(), local.earliest()]
                .into_iter()
                .flatten()
                .map(|date| date.timestamp_millis())
                .find(|&date| date <= latest)
        })?;
    Some((id.to_ascii_lowercase(), timestamp.try_into().ok()?))
}

pub(super) fn is_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

#[cfg(test)]
mod tests {
    use std::{fs, io::Write};

    use super::*;
    use crate::adapters::{antigravity, AdapterEvent};

    #[test]
    fn a_desktop_stop_retires_only_the_matching_turn_and_the_next_turn_starts() {
        let root = std::env::temp_dir().join(format!("mopet-ag-stop-{}", std::process::id()));
        let stopped = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
        let other = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
        let now = Local::now();
        let started = (now - chrono::TimeDelta::seconds(5)).to_rfc3339();
        let transcript = |id: &str| {
            root.join(id)
                .join(".system_generated/logs/transcript.jsonl")
        };
        let input = |time: &str| serde_json::json!({"type":"USER_INPUT","source":"USER_EXPLICIT","created_at":time,"content":"test"});
        for id in [stopped, other] {
            let file = transcript(id);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, format!("{}\n", input(&started))).unwrap();
        }
        let log = root.join("language_server.log");
        let mut cancellations = CancellationLog::new(vec![log.clone()]);
        let now_ms = now.timestamp_millis() as u64;
        let mut adapter = super::super::LogAdapter::<antigravity::Antigravity>::new(
            root.clone(),
            antigravity::locate,
            now_ms,
        )
        .with_task_filter(move |tasks, now| cancellations.remove_cancelled(tasks, now));
        assert_eq!(adapter.poll(now_ms, |_| {}).len(), 2);
        let mut log = File::create(log).unwrap();
        write!(log, "ERROR: logging before google.Init: I{}   88122 rpcs_backend.go:484] CancelCascadeInvocation requested: cascade_id={stopped} kill_background_tasks=false", now.format("%m%d %H:%M:%S%.6f")).unwrap();
        assert!(adapter.poll(now_ms + 1600, |_| {}).is_empty());
        writeln!(log).unwrap();
        log.set_modified(SystemTime::from(now - chrono::TimeDelta::milliseconds(5)))
            .unwrap();
        assert!(matches!(
            adapter.poll(now_ms + 3200, |_| {}).as_slice(),
            [AdapterEvent::Remove(id)] if id == &format!("ag:{stopped}")
        ));
        let mut file = File::options()
            .append(true)
            .open(transcript(stopped))
            .unwrap();
        let resumed = (now + chrono::TimeDelta::seconds(4)).to_rfc3339();
        writeln!(file, "{}", input(&resumed)).unwrap();
        assert!(matches!(
            adapter.poll(now_ms + 4800, |_| {}).as_slice(),
            [AdapterEvent::Upsert(task)] if task.task_id == format!("ag:{stopped}")
        ));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parses_variants_across_new_year_using_the_local_file_time() {
        let id = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
        let january = Local.with_ymd_and_hms(2027, 1, 1, 0, 0, 5).unwrap();
        let december = Local.with_ymd_and_hms(2026, 12, 31, 23, 59, 55).unwrap();
        let line = format!(
            "W1231 23:59:55.000000  12 other.go:71] CancelCascadeSteps requested: cascade_id={id}"
        );
        assert_eq!(
            parse(&line, january),
            Some((id.into(), december.timestamp_millis() as u64))
        );
        assert!(parse(&line.replace("requested:", "failed:"), january).is_none());
    }
}
