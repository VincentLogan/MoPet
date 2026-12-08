use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use serde::Deserialize;
use serde_json::Value;

use super::{reset_time, AgentQuota, QuotaStatus, QuotaWindow};
use crate::adapters::{
    codex::rollouts,
    logs::{epoch_ms, timestamp},
};

const TAIL_BYTES: u64 = 256 * 1024;
const EXTENDED_TAIL_BYTES: u64 = 4 * 1024 * 1024;
const FILE_LIMIT: usize = 10;

#[derive(Deserialize)]
struct Row {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    timestamp: Value,
    payload: Payload,
}

#[derive(Deserialize)]
struct Payload {
    #[serde(rename = "type")]
    kind: String,
    rate_limits: Limits,
}

#[derive(Deserialize)]
struct Limits {
    limit_id: Option<String>,
    primary: Option<Window>,
    secondary: Option<Window>,
}

#[derive(Deserialize)]
struct Window {
    used_percent: Option<f64>,
    window_minutes: Option<u64>,
    #[serde(default)]
    resets_at: Value,
}

impl Window {
    fn kind(&self) -> Option<bool> {
        match self.window_minutes {
            Some(240..=360) => Some(false),
            Some(7200..) => Some(true),
            _ => None,
        }
    }

    fn remaining(&self, now: u64) -> Option<QuotaWindow> {
        let used = self.used_percent?;
        let resets_at = reset_time(&self.resets_at);
        Some(if resets_at.is_some_and(|time| now >= time) {
            QuotaWindow {
                remaining_pct: 100,
                resets_at: None,
            }
        } else {
            QuotaWindow {
                remaining_pct: (100.0 - used).clamp(0.0, 100.0).round() as u8,
                resets_at,
            }
        })
    }
}

fn tail(path: &Path, modified: u64, now: u64) -> Option<(u64, AgentQuota)> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    read_tail(&mut file, len, TAIL_BYTES, modified, now).or_else(|| {
        (len > TAIL_BYTES).then(|| read_tail(&mut file, len, EXTENDED_TAIL_BYTES, modified, now))?
    })
}

fn read_tail(
    file: &mut File,
    len: u64,
    budget: u64,
    modified: u64,
    now: u64,
) -> Option<(u64, AgentQuota)> {
    let start = len.saturating_sub(budget);
    file.seek(SeekFrom::Start(start.saturating_sub(1))).ok()?;
    let mut bytes = Vec::new();
    file.take(len - start.saturating_sub(1))
        .read_to_end(&mut bytes)
        .ok()?;
    let bytes = if start > 0 {
        &bytes[bytes.iter().position(|&byte| byte == b'\n')? + 1..]
    } else {
        &bytes
    };
    for line in bytes.rsplit(|&byte| byte == b'\n') {
        // Conversations share the file. Only quota events reach the deserializer.
        if !line.windows(13).any(|word| word == b"\"rate_limits\"")
            || !line.windows(13).any(|word| word == b"\"token_count\"")
        {
            continue;
        }
        let Ok(row) = serde_json::from_slice::<Row>(line) else {
            continue;
        };
        if row.kind != "event_msg" || row.payload.kind != "token_count" {
            continue;
        }
        let Limits {
            limit_id,
            primary,
            secondary,
        } = &row.payload.rate_limits;
        // Model-specific counters can have a separate window and must not mask the account quota.
        if limit_id.as_deref().is_some_and(|id| id != "codex") {
            continue;
        }
        let windows = [primary.as_ref(), secondary.as_ref()];
        let choose = |weekly: bool| {
            windows
                .into_iter()
                .flatten()
                .filter(|window| window.kind() == Some(weekly))
                .find_map(|window| window.remaining(now))
                .or_else(|| {
                    windows[usize::from(weekly)]
                        .filter(|window| window.kind().is_none())?
                        .remaining(now)
                })
        };
        let (five_hour, weekly) = (choose(false), choose(true));
        if five_hour.is_some() || weekly.is_some() {
            return Some((
                timestamp(&row.timestamp).unwrap_or(modified),
                AgentQuota {
                    five_hour,
                    weekly,
                    updated_at: Some(now),
                    ..AgentQuota::status(QuotaStatus::Ready, None)
                },
            ));
        }
    }
    None
}

pub fn query(root: &Path, now: u64, active: impl Fn() -> bool) -> Option<AgentQuota> {
    if !active() {
        return None;
    }
    let mut paths: Vec<_> = rollouts(root)
        .take_while(|_| active())
        .filter_map(|path| {
            let time = fs::metadata(&path).ok()?.modified().ok()?;
            Some((time, path))
        })
        .collect();
    paths.sort_unstable_by(|left, right| right.cmp(left));
    let mut latest = None;
    for (modified, path) in paths.into_iter().take(FILE_LIMIT) {
        if !active() {
            return None;
        }
        if let Some(result) = tail(&path, epoch_ms(modified), now) {
            if latest.as_ref().is_none_or(|(time, _)| result.0 > *time) {
                latest = Some(result);
            }
        }
    }
    active().then(|| {
        latest.map_or_else(
            || AgentQuota::unavailable("暂无本地 Codex 额度记录", now),
            |(_, quota)| quota,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn reads_recent_quota_events_only_and_resets_expired_windows() {
        let root = std::env::temp_dir().join(format!("mopet-quota-codex-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let now = 1_900_000_000_000;
        let mut file = File::create(root.join("rollout-test.jsonl")).unwrap();
        file.write_all(&vec![b'x'; 300_000]).unwrap();
        writeln!(file).unwrap();
        let event = r#"{"timestamp":1900000000,"type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"window_minutes":10080,"used_percent":52,"resets_at":1899999999},"secondary":{"window_minutes":300,"used_percent":11.7,"resets_at":1900000010}}}}"#;
        writeln!(file, "{event}").unwrap();
        writeln!(
            file,
            r#"{{"type":"response_item","payload":{{"type":"message","rate_limits":{{}}}}}}"#
        )
        .unwrap();
        write!(file, "{{invalid").unwrap();
        let quota = query(&root, now, || true).unwrap();
        assert_eq!(
            quota.five_hour.unwrap(),
            QuotaWindow {
                remaining_pct: 88,
                resets_at: Some(1_900_000_010_000)
            }
        );
        assert_eq!(
            quota.weekly.unwrap(),
            QuotaWindow {
                remaining_pct: 100,
                resets_at: None
            }
        );
        assert!(query(&root, now, || false).is_none());
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(
            query(&root, now, || true).unwrap().status,
            QuotaStatus::Unavailable
        );
    }

    #[test]
    fn finds_account_quota_behind_large_output_and_model_quota() {
        let path = std::env::temp_dir().join(format!("mopet-quota-tail-{}", std::process::id()));
        let mut file = File::create(&path).unwrap();
        writeln!(file, r#"{{"timestamp":1900000000,"type":"event_msg","payload":{{"type":"token_count","rate_limits":{{"limit_id":"codex","primary":{{"window_minutes":300,"used_percent":3.0,"resets_at":1900017500}}}}}}}}"#).unwrap();
        file.write_all(&vec![b'x'; TAIL_BYTES as usize + 1024])
            .unwrap();
        writeln!(file).unwrap();
        writeln!(file, r#"{{"timestamp":1900000001,"type":"event_msg","payload":{{"type":"token_count","rate_limits":{{"limit_id":"codex_test_model","primary":{{"window_minutes":300,"used_percent":0,"resets_at":1900017500}}}}}}}}"#).unwrap();
        let now = 1_900_000_002_000;
        assert_eq!(
            tail(&path, now, now).unwrap().1.five_hour.unwrap(),
            QuotaWindow {
                remaining_pct: 97,
                resets_at: Some(1_900_017_500_000),
            }
        );
        fs::remove_file(path).unwrap();
    }
}
