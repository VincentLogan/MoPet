use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::{Config, AGENTS};
use crate::platform::WindowHint;
use crate::skins::SkinLibrary;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskState {
    Work,
    Wait,
    Grin,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub task_id: String,
    pub agent_id: String,
    pub source: String,
    pub state: TaskState,
    pub title: String,
    pub project_name: String,
    pub started_at: u64,
    pub duration_sec: u64,
    pub context_pct: Option<u8>,
    pub window_hint: Option<WindowHint>,
    pub updated_at: u64,
}

impl Task {
    pub fn duration_at(&self, now: u64) -> u64 {
        match self.state {
            TaskState::Work => self
                .duration_sec
                .saturating_add(now.saturating_sub(self.updated_at) / 1000),
            TaskState::Wait | TaskState::Grin => self.duration_sec,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pet {
    pub id: String,
    pub agent_id: String,
    pub task: Option<Task>,
    pub skin_id: Option<String>,
    pub badge: Option<usize>,
    pub overflow_count: usize,
}

struct Entry {
    task: Task,
    skin_id: Option<String>,
}

#[derive(Default)]
pub struct TaskManager {
    entries: Vec<Entry>,
    dismissed: BTreeMap<String, u64>,
}

impl TaskManager {
    pub fn tasks(&self) -> impl DoubleEndedIterator<Item = &Task> {
        self.entries.iter().map(|entry| &entry.task)
    }

    pub fn get(&self, task_id: &str) -> Option<&Task> {
        self.tasks().find(|task| task.task_id == task_id)
    }

    pub fn apply(&mut self, task: Task, config: &Config, library: &SkinLibrary) -> bool {
        if task.task_id.is_empty() || !AGENTS.contains(&task.agent_id.as_str()) {
            return false;
        }
        if self
            .dismissed
            .get(&task.task_id)
            .is_some_and(|started| *started >= task.started_at)
        {
            return false;
        }
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.task.task_id == task.task_id)
        {
            if entry.task.agent_id != task.agent_id
                || entry.task.started_at > task.started_at
                || entry.task.updated_at > task.updated_at
                || entry.task == task
            {
                return false;
            }
            entry.task = task;
        } else {
            let preferred = config
                .agents
                .get(&task.agent_id)
                .map(|agent| agent.skin_id.as_str())
                .unwrap_or_default();
            let primary = library.primary(&task.agent_id, preferred);
            let skin_in_use = |id: &str| {
                self.entries.iter().any(|entry| {
                    entry.task.agent_id == task.agent_id && entry.skin_id.as_deref() == Some(id)
                })
            };
            let skin_id = primary
                .filter(|skin| !skin_in_use(&skin.id))
                .or_else(|| {
                    library
                        .for_agent(&task.agent_id)
                        .find(|skin| !skin_in_use(&skin.id))
                })
                .or(primary)
                .map(|skin| skin.id.clone());
            self.entries.push(Entry { task, skin_id });
        }
        true
    }

    pub fn dismiss(&mut self, task_id: &str) -> bool {
        let Some(started) = self
            .get(task_id)
            .filter(|task| task.state == TaskState::Grin)
            .map(|task| task.started_at)
        else {
            return false;
        };
        self.dismissed.insert(task_id.to_owned(), started);
        self.remove(task_id)
    }

    pub fn remove(&mut self, task_id: &str) -> bool {
        let len = self.entries.len();
        self.entries.retain(|entry| entry.task.task_id != task_id);
        self.entries.len() != len
    }

    pub fn swap_tasks(&mut self, from: &str, to: &str) -> bool {
        let index = |id: &str| {
            self.entries
                .iter()
                .position(|entry| entry.task.task_id == id)
        };
        match (index(from), index(to)) {
            (Some(a), Some(b))
                if a != b && self.entries[a].task.agent_id == self.entries[b].task.agent_id =>
            {
                self.entries.swap(a, b);
                true
            }
            _ => false,
        }
    }

    pub fn expire(&mut self, now: u64, auto_retire_sec: u64) -> bool {
        if auto_retire_sec == 0 {
            return false;
        }
        let len = self.entries.len();
        let dismissed = &mut self.dismissed;
        self.entries.retain(|entry| {
            let expired = entry.task.state == TaskState::Grin
                && now.saturating_sub(entry.task.updated_at)
                    >= auto_retire_sec.saturating_mul(1000);
            if expired {
                dismissed.insert(entry.task.task_id.clone(), entry.task.started_at);
            }
            !expired
        });
        self.entries.len() != len
    }

    pub fn visible_pets(&self, config: &Config, library: &SkinLibrary) -> Vec<Pet> {
        let mut pets = Vec::new();
        for agent_id in config.agent_order.iter().map(String::as_str) {
            let Some(agent) = config.agents.get(agent_id).filter(|agent| agent.enabled) else {
                continue;
            };
            let tasks: Vec<_> = self
                .entries
                .iter()
                .filter(|entry| entry.task.agent_id == agent_id)
                .collect();
            let primary = library.primary(agent_id, &agent.skin_id);
            let primary_id = format!("slot-{agent_id}-0");
            if tasks.is_empty() {
                pets.push(Pet {
                    id: primary_id,
                    agent_id: agent_id.to_owned(),
                    task: None,
                    skin_id: primary.map(|skin| skin.id.clone()),
                    badge: None,
                    overflow_count: 0,
                });
                continue;
            }
            let cap = config.max_pets.max(1);
            let visible = tasks
                .iter()
                .take(cap)
                .map(|entry| {
                    let assigned = entry
                        .skin_id
                        .as_deref()
                        .and_then(|id| library.for_agent(agent_id).find(|skin| skin.id == id));
                    let effective = assigned.or(primary).map(|skin| skin.id.as_str());
                    (*entry, effective)
                })
                .collect::<Vec<_>>();
            let mut counts = BTreeMap::new();
            for (_, skin) in &visible {
                *counts.entry(*skin).or_insert(0) += 1;
            }
            for (index, (entry, skin)) in visible.into_iter().enumerate() {
                pets.push(Pet {
                    id: format!("slot-{agent_id}-{index}"),
                    agent_id: agent_id.to_owned(),
                    task: Some(entry.task.clone()),
                    skin_id: skin.map(str::to_owned),
                    badge: (counts[&skin] > 1).then_some(index + 1),
                    overflow_count: if index + 1 == cap {
                        tasks.len().saturating_sub(cap)
                    } else {
                        0
                    },
                });
            }
        }
        pets
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs};

    fn task(id: &str, state: TaskState) -> Task {
        Task {
            task_id: id.into(),
            agent_id: "codex".into(),
            source: "cli".into(),
            state,
            title: "测试任务".into(),
            project_name: "MoPet".into(),
            started_at: 1_000,
            duration_sec: 4,
            context_pct: None,
            window_hint: None,
            updated_at: 5_000,
        }
    }

    #[test]
    fn caps_duplicate_pets_and_keeps_completed_tasks_until_dismissed() {
        let config = Config {
            max_pets: 2,
            ..Config::default()
        };
        let library = SkinLibrary::default();
        let mut manager = TaskManager::default();
        manager.apply(task("first", TaskState::Grin), &config, &library);
        manager.apply(task("second", TaskState::Grin), &config, &library);
        manager.apply(task("third", TaskState::Work), &config, &library);
        assert!(!manager.expire(25_000, 0));
        let pets = manager.visible_pets(&config, &library);
        assert_eq!(pets[1].badge, Some(1));
        assert_eq!(pets[2].badge, Some(2));
        assert_eq!(pets[2].overflow_count, 1);
        assert!(manager.dismiss("first"));
        assert!(!manager.dismiss("third"));
        assert!(manager.expire(6_000, 1));
        assert_eq!(manager.tasks().count(), 1);
        let last = &manager.visible_pets(&config, &library)[1];
        assert_eq!(last.id, "slot-codex-0");
        assert_eq!(last.task.as_ref().unwrap().task_id, "third");
        manager.remove("third");
        assert_eq!(
            manager.visible_pets(&config, &library)[1].id,
            "slot-codex-0"
        );
    }

    #[test]
    fn first_task_reuses_primary_and_same_agent_swaps_keep_groups_intact() {
        let mut config = Config::default();
        let library = SkinLibrary::default();
        let mut manager = TaskManager::default();
        let idle_id = manager.visible_pets(&config, &library)[1].id.clone();
        manager.apply(task("first", TaskState::Work), &config, &library);
        assert_eq!(manager.visible_pets(&config, &library)[1].id, idle_id);
        let mut other_agent = task("other", TaskState::Work);
        other_agent.agent_id = "antigravity".into();
        manager.apply(other_agent, &config, &library);
        manager.apply(task("second", TaskState::Wait), &config, &library);
        assert!(!manager.swap_tasks("first", "other"));
        assert!(manager.swap_tasks("first", "second"));
        assert!(config.swap_agents("codex", "antigravity"));
        let pets = manager.visible_pets(&config, &library);
        let ids = pets
            .iter()
            .map(|pet| pet.task.as_ref().unwrap().task_id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(ids, ["second", "first", "other"]);
        assert_eq!(pets[0].id, idle_id);
    }

    #[test]
    fn only_work_state_advances_after_last_update() {
        assert_eq!(task("work", TaskState::Work).duration_at(7_999), 6);
        assert_eq!(task("wait", TaskState::Wait).duration_at(8_000), 4);
        assert_eq!(task("grin", TaskState::Grin).duration_at(8_000), 4);
    }

    #[test]
    fn keeps_skin_bindings_when_a_completed_pet_retires() {
        let root = env::temp_dir().join(format!("mopet-skin-bindings-{}", std::process::id()));
        for name in ["default", "extra"] {
            let skin = root.join("codex").join(name);
            fs::create_dir_all(&skin).unwrap();
            fs::write(skin.join("idle.webp"), []).unwrap();
        }
        let library = SkinLibrary::scan(&root, None, None);
        let config = Config::default();
        let mut manager = TaskManager::default();
        manager.apply(task("first", TaskState::Grin), &config, &library);
        manager.apply(task("second", TaskState::Work), &config, &library);
        let pets = manager.visible_pets(&config, &library);
        assert_eq!(pets[1].skin_id.as_deref(), Some("default"));
        assert_eq!(pets[2].skin_id.as_deref(), Some("extra"));

        assert!(manager.dismiss("first"));
        manager.apply(task("third", TaskState::Work), &config, &library);
        let pets = manager.visible_pets(&config, &library);
        assert_eq!(pets[1].skin_id.as_deref(), Some("extra"));
        assert_eq!(pets[2].skin_id.as_deref(), Some("default"));
        fs::remove_dir_all(root).unwrap();
    }
}
