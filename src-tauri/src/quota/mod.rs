mod antigravity;
mod codex;

use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Condvar, Mutex},
    time::{Duration, Instant},
};

use serde::Serialize;
use serde_json::Value;

use crate::{
    adapters::logs::timestamp,
    config::{Config, AGENTS},
    state::now_ms,
};

const PROVIDERS: [&str; 2] = ["antigravity", "codex"];
const CACHE_MAX_AGE_MS: u64 = 30 * 60 * 1000;
pub type Quotas = BTreeMap<String, AgentQuota>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaWindow {
    pub remaining_pct: u8,
    pub resets_at: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum QuotaStatus {
    Disabled,
    Loading,
    Ready,
    Unavailable,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentQuota {
    pub status: QuotaStatus,
    pub five_hour: Option<QuotaWindow>,
    pub weekly: Option<QuotaWindow>,
    pub note: Option<&'static str>,
    pub extra_summary: Option<String>,
    pub updated_at: Option<u64>,
    #[serde(skip)]
    cache_note: Option<&'static str>,
}

impl AgentQuota {
    fn status(status: QuotaStatus, note: Option<&'static str>) -> Self {
        Self {
            status,
            note,
            five_hour: None,
            weekly: None,
            extra_summary: None,
            updated_at: None,
            cache_note: None,
        }
    }

    fn unavailable(note: &'static str, now: u64) -> Self {
        Self {
            updated_at: Some(now),
            ..Self::status(QuotaStatus::Unavailable, Some(note))
        }
    }

    fn transient(note: &'static str, cache_note: &'static str, now: u64) -> Self {
        Self {
            cache_note: Some(cache_note),
            ..Self::unavailable(note, now)
        }
    }
}

pub fn merge_result(previous: Option<&AgentQuota>, next: AgentQuota, now: u64) -> AgentQuota {
    if let Some((note, previous)) = next.cache_note.zip(previous).filter(|(_, previous)| {
        previous.status == QuotaStatus::Ready
            && (previous.five_hour.is_some() || previous.weekly.is_some())
            && previous
                .updated_at
                .is_some_and(|at| now.saturating_sub(at) <= CACHE_MAX_AGE_MS)
    }) {
        return AgentQuota {
            note: Some(note),
            ..previous.clone()
        };
    }
    next
}

fn reset_time(value: &Value) -> Option<u64> {
    timestamp(value).filter(|&time| time >= 946_684_800_000)
}

pub fn reconcile(config: &Config, quotas: &mut Quotas) {
    let plan = Plan::from(config);
    for (index, agent) in AGENTS.into_iter().enumerate() {
        let next = if !config.quota_polling_active() {
            AgentQuota::status(QuotaStatus::Disabled, None)
        } else if index >= PROVIDERS.len() {
            let note = if agent == "deepseek" {
                "按量计费，无 5h/周额度"
            } else {
                "暂未接入"
            };
            AgentQuota::status(QuotaStatus::Unsupported, Some(note))
        } else if !plan.providers[index] {
            AgentQuota::status(QuotaStatus::Disabled, Some("该 Agent 已关闭"))
        } else if plan.interval == 0
            && quotas.get(agent).is_none_or(|quota| {
                matches!(quota.status, QuotaStatus::Disabled | QuotaStatus::Loading)
            })
        {
            AgentQuota::status(QuotaStatus::Unavailable, Some("等待手动刷新"))
        } else if quotas
            .get(agent)
            .is_some_and(|quota| quota.status != QuotaStatus::Disabled)
        {
            continue;
        } else {
            AgentQuota::status(QuotaStatus::Loading, None)
        };
        quotas.insert(agent.into(), next);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Plan {
    providers: [bool; 2],
    interval: u64,
}

impl From<&Config> for Plan {
    fn from(config: &Config) -> Self {
        Self {
            providers: PROVIDERS.map(|agent| {
                config.quota_polling_active()
                    && config.agents.get(agent).is_some_and(|agent| agent.enabled)
            }),
            interval: config.quota.poll_interval_sec,
        }
    }
}

impl Plan {
    fn active(self) -> bool {
        self.providers.into_iter().any(|enabled| enabled)
    }
    fn automatic(self) -> bool {
        self.active() && self.interval > 0
    }
}

struct Schedule {
    plan: Plan,
    generation: u64,
    next: Option<Instant>,
    requested: bool,
}

pub struct Poller {
    schedule: Mutex<Schedule>,
    wake: Condvar,
}

impl Poller {
    pub fn new(config: &Config) -> Self {
        let plan = Plan::from(config);
        Self {
            schedule: Mutex::new(Schedule {
                plan,
                generation: 0,
                next: plan.automatic().then(Instant::now),
                requested: false,
            }),
            wake: Condvar::new(),
        }
    }

    pub fn configure(&self, config: &Config) {
        let mut schedule = self.schedule.lock().unwrap();
        let plan = Plan::from(config);
        if schedule.plan != plan {
            schedule.plan = plan;
            schedule.generation += 1;
            schedule.next = plan.automatic().then(Instant::now);
            schedule.requested = false;
            self.wake.notify_one();
        }
    }

    pub fn request(&self) -> bool {
        let mut schedule = self.schedule.lock().unwrap();
        if !schedule.plan.active() {
            return false;
        }
        schedule.requested = true;
        self.wake.notify_one();
        true
    }

    fn wait(&self) -> (Plan, u64) {
        let mut schedule = self.schedule.lock().unwrap();
        loop {
            let now = Instant::now();
            if schedule.requested || schedule.next.is_some_and(|next| next <= now) {
                schedule.requested = false;
                let plan = schedule.plan;
                schedule.next = plan
                    .automatic()
                    .then(|| now + Duration::from_secs(plan.interval));
                return (plan, schedule.generation);
            }
            schedule = if let Some(next) = schedule.next {
                self.wake
                    .wait_timeout(schedule, next.saturating_duration_since(now))
                    .unwrap()
                    .0
            } else {
                self.wake.wait(schedule).unwrap()
            };
        }
    }

    pub fn current(&self, generation: u64) -> bool {
        self.schedule.lock().unwrap().generation == generation
    }

    // The same short lock gates subprocess creation and configuration changes.
    fn start_if_current<T>(&self, generation: u64, start: impl FnOnce() -> T) -> Option<T> {
        let schedule = self.schedule.lock().unwrap();
        (schedule.generation == generation).then(start)
    }

    pub fn run(&self, home: &Path, mut publish: impl FnMut(u64, &'static str, AgentQuota)) {
        let mut agy = antigravity::Cli::default();
        loop {
            let (plan, generation) = self.wait();
            // A slow CLI must not delay the local Codex result.
            if plan.providers[1] && self.current(generation) {
                let root = crate::adapters::codex::session_root(home);
                if let Some(result) = codex::query(&root, now_ms(), || self.current(generation)) {
                    publish(generation, "codex", result);
                }
            }
            if plan.providers[0] && self.current(generation) {
                if let Some(result) = agy.query(home, self, generation) {
                    publish(generation, "antigravity", result);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_fresh_quota_on_transient_failure_and_clears_it_on_auth_failure() {
        let ready = AgentQuota {
            five_hour: Some(QuotaWindow {
                remaining_pct: 97,
                resets_at: Some(5000),
            }),
            extra_summary: Some("其他模型 周 80%".into()),
            updated_at: Some(1000),
            ..AgentQuota::status(QuotaStatus::Ready, None)
        };
        let timeout = AgentQuota::transient("查询超时", "上次刷新超时，暂显示缓存", 2000);
        let cached = merge_result(Some(&ready), timeout.clone(), 2000);
        assert_eq!(
            cached,
            AgentQuota {
                note: Some("上次刷新超时，暂显示缓存"),
                ..ready.clone()
            }
        );
        let transient = AgentQuota::transient("查询失败", "上次刷新失败，暂显示缓存", 2500);
        assert_eq!(
            merge_result(Some(&cached), transient, 2500).updated_at,
            ready.updated_at
        );
        assert_eq!(merge_result(Some(&cached), ready.clone(), 3000).note, None);
        let auth = AgentQuota::unavailable("请先登录", 3000);
        assert_eq!(merge_result(Some(&cached), auth.clone(), 3000), auth);
        assert_eq!(
            merge_result(Some(&cached), timeout.clone(), 1001 + CACHE_MAX_AGE_MS),
            timeout
        );
        assert_eq!(
            merge_result(None, timeout, 3000).status,
            QuotaStatus::Unavailable
        );
    }

    #[test]
    fn disables_queries_and_cancels_work_until_explicitly_enabled() {
        let mut config: Config = serde_json::from_str(r#"{"dock":{"size":104}}"#).unwrap();
        assert_eq!(config.quota.poll_interval_sec, 120);
        assert!(config.quota_polling_active());
        let poller = Poller::new(&config);
        let (_, automatic) = poller.wait();
        config.quota.enabled = false;
        poller.configure(&config);
        assert!(!poller.request());
        assert!(!poller.current(automatic));
        assert!(poller
            .start_if_current(automatic, || panic!("must not run"))
            .is_none());
        config.quota.enabled = true;
        config.quota.show_five_hour = false;
        config.quota.show_weekly = false;
        poller.configure(&config);
        assert!(!poller.request());
        config.quota.show_weekly = true;
        config.quota.poll_interval_sec = 0;
        config.agents.get_mut("antigravity").unwrap().enabled = false;
        poller.configure(&config);
        assert!(poller.schedule.lock().unwrap().next.is_none());
        assert!(poller.request());
        let (plan, _) = poller.wait();
        assert_eq!(plan.providers, [false, true]);
        config.quota.poll_interval_sec = 1;
        config.normalize();
        assert_eq!(config.quota.poll_interval_sec, 60);
    }
}
