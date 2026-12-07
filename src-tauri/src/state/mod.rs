use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::{Config, AGENTS};
use crate::platform::WindowHint;
use crate::skins::SkinLibrary;

const COMPLETION_NOTICE_MS: u64 = 8_000;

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
    pub completion_deadline: Option<u64>,
    pub skin_id: Option<String>,
    pub badge: Option<usize>,
    pub overflow_count: usize,
}

struct Entry {
    task: Task,
    skin_id: Option<String>,
    completion_deadline: Option<u64>,
    primary: bool,
    admission_order: u64,
}

#[derive(Default)]
pub struct TaskManager {
    entries: Vec<Entry>,
    dismissed: BTreeMap<String, u64>,
    next_admission: u64,
}

impl TaskManager {
    pub fn tasks(&self) -> impl DoubleEndedIterator<Item = &Task> {
        self.entries.iter().map(|entry| &entry.task)
    }

    pub fn get(&self, task_id: &str) -> Option<&Task> {
        self.tasks().find(|task| task.task_id == task_id)
    }

    pub fn apply(&mut self, task: Task, config: &Config, library: &SkinLibrary) -> bool {
        let now = now_ms();
        let expired = self.expire(now);
        if task.task_id.is_empty() || !AGENTS.contains(&task.agent_id.as_str()) {
            return expired;
        }
        if self
            .dismissed
            .get(&task.task_id)
            .is_some_and(|started| *started >= task.started_at)
        {
            return expired;
        }
        let deadline =
            (task.state == TaskState::Grin).then(|| now.saturating_add(COMPLETION_NOTICE_MS));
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
                return expired;
            }
            if task.started_at != entry.task.started_at
                || entry.completion_deadline.is_none()
                || deadline.is_none()
            {
                entry.completion_deadline = deadline;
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
            self.entries.push(Entry {
                primary: !self
                    .entries
                    .iter()
                    .any(|entry| entry.task.agent_id == task.agent_id),
                task,
                skin_id,
                completion_deadline: deadline,
                admission_order: self.next_admission,
            });
            self.next_admission += 1;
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
        if self.entries.len() == len {
            return false;
        }
        self.promote_primaries();
        true
    }

    fn promote_primaries(&mut self) {
        for agent in AGENTS {
            if self
                .entries
                .iter()
                .any(|entry| entry.primary && entry.task.agent_id == agent)
            {
                continue;
            }
            if let Some(entry) = self
                .entries
                .iter_mut()
                .filter(|entry| entry.task.agent_id == agent)
                .min_by_key(|entry| entry.admission_order)
            {
                entry.primary = true;
            }
        }
    }

    pub fn swap_tasks(&mut self, from: &str, to: &str) -> bool {
        let index = |id: &str| {
            self.entries
                .iter()
                .position(|entry| entry.task.task_id == id)
        };
        let (Some(a), Some(b)) = (index(from), index(to)) else {
            return false;
        };
        let primary_a = self.entries[a].primary;
        let primary_b = self.entries[b].primary;
        let same_agent = self.entries[a].task.agent_id == self.entries[b].task.agent_id;
        if a == b || (primary_a && primary_b) || (primary_a != primary_b && !same_agent) {
            return false;
        }
        let admission_a = self.entries[a].admission_order;
        let admission_b = self.entries[b].admission_order;
        self.entries.swap(a, b);
        self.entries[a].primary = primary_a;
        self.entries[b].primary = primary_b;
        if same_agent {
            self.entries[a].admission_order = admission_a;
            self.entries[b].admission_order = admission_b;
        }
        true
    }

    pub fn expire(&mut self, now: u64) -> bool {
        let len = self.entries.len();
        let dismissed = &mut self.dismissed;
        self.entries.retain(|entry| {
            let expired = entry
                .completion_deadline
                .is_some_and(|deadline| now >= deadline);
            if expired {
                dismissed.insert(entry.task.task_id.clone(), entry.task.started_at);
            }
            !expired
        });
        if self.entries.len() == len {
            return false;
        }
        self.promote_primaries();
        true
    }

    pub fn visible_pets(&self, config: &Config, library: &SkinLibrary) -> Vec<Pet> {
        let mut pets = Vec::new();
        let mut clones = Vec::new();
        for agent_id in config.agent_order.iter().map(String::as_str) {
            let Some(agent) = config.agents.get(agent_id).filter(|agent| agent.enabled) else {
                continue;
            };
            let mut tasks: Vec<_> = self
                .entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.task.agent_id == agent_id)
                .collect();
            let primary = library.primary(agent_id, &agent.skin_id);
            let primary_id = format!("slot-{agent_id}-0");
            if tasks.is_empty() {
                pets.push(Pet {
                    id: primary_id,
                    agent_id: agent_id.to_owned(),
                    task: None,
                    completion_deadline: None,
                    skin_id: primary.map(|skin| skin.id.clone()),
                    badge: None,
                    overflow_count: 0,
                });
                continue;
            }
            let cap = config.max_pets.max(1);
            let overflow = tasks.len().saturating_sub(cap);
            // Global swaps change positions without letting a hidden task take an occupied slot.
            tasks.sort_unstable_by_key(|(_, entry)| (!entry.primary, entry.admission_order));
            tasks.truncate(cap);
            tasks.sort_unstable_by_key(|(order, entry)| (!entry.primary, *order));
            let visible = tasks
                .iter()
                .map(|&(order, entry)| {
                    let assigned = entry
                        .skin_id
                        .as_deref()
                        .and_then(|id| library.for_agent(agent_id).find(|skin| skin.id == id));
                    let effective = assigned.or(primary).map(|skin| skin.id.as_str());
                    (order, entry, effective)
                })
                .collect::<Vec<_>>();
            let mut counts = BTreeMap::new();
            for (_, _, skin) in &visible {
                *counts.entry(*skin).or_insert(0) += 1;
            }
            for (index, (order, entry, skin)) in visible.into_iter().enumerate() {
                let pet = Pet {
                    id: if entry.primary {
                        primary_id.clone()
                    } else {
                        format!("clone-{}", entry.task.task_id)
                    },
                    agent_id: agent_id.to_owned(),
                    task: Some(entry.task.clone()),
                    completion_deadline: entry.completion_deadline,
                    skin_id: skin.map(str::to_owned),
                    badge: (counts[&skin] > 1).then_some(index + 1),
                    overflow_count: if index + 1 == cap { overflow } else { 0 },
                };
                if entry.primary {
                    pets.push(pet);
                } else {
                    clones.push((order, pet));
                }
            }
        }
        clones.sort_unstable_by_key(|(order, _)| *order);
        pets.extend(clones.into_iter().map(|(_, pet)| pet));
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
    fn caps_duplicate_pets_and_removes_completed_tasks_on_dismissal_or_expiry() {
        let config = Config {
            max_pets: 2,
            ..Config::default()
        };
        let library = SkinLibrary::default();
        let mut manager = TaskManager::default();
        manager.apply(task("first", TaskState::Grin), &config, &library);
        manager.apply(task("second", TaskState::Grin), &config, &library);
        manager.apply(task("third", TaskState::Work), &config, &library);
        let deadline = manager.entries[1].completion_deadline.unwrap();
        assert!(!manager.expire(deadline - COMPLETION_NOTICE_MS));
        let pets = manager.visible_pets(&config, &library);
        assert_eq!(pets[1].badge, Some(1));
        assert_eq!(pets[2].badge, Some(2));
        assert_eq!(pets[2].overflow_count, 1);
        assert!(manager.dismiss("first"));
        assert!(!manager.dismiss("third"));
        assert!(manager.expire(deadline));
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
    fn completion_uses_original_deadline_and_next_task_reuses_primary_slot() {
        let config = Config::default();
        let library = SkinLibrary::default();
        let mut manager = TaskManager::default();
        let mut completed = task("completed", TaskState::Grin);
        assert!(manager.apply(completed.clone(), &config, &library));
        let deadline = manager.entries[0].completion_deadline.unwrap();
        completed.updated_at += 1;
        completed.context_pct = Some(30);
        assert!(manager.apply(completed.clone(), &config, &library));
        assert_eq!(manager.entries[0].completion_deadline, Some(deadline));
        assert!(!manager.expire(deadline - 1));
        assert!(manager.expire(deadline));
        assert!(!manager.apply(completed, &config, &library));
        assert!(manager.apply(task("next", TaskState::Work), &config, &library));
        let pets = manager.visible_pets(&config, &library);
        let codex: Vec<_> = pets.iter().filter(|pet| pet.agent_id == "codex").collect();
        assert_eq!(codex.len(), 1);
        assert_eq!(codex[0].id, "slot-codex-0");
        assert_eq!(codex[0].task.as_ref().unwrap().task_id, "next");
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
        assert_eq!(ids, ["second", "other", "first"]);
        assert_eq!(pets[0].id, idle_id);
    }

    #[test]
    fn clones_follow_global_order_keep_ids_and_promote_without_regrouping() {
        let config = Config {
            agent_order: vec!["codex".into(), "antigravity".into()],
            max_pets: 3,
            ..Config::default()
        };
        let library = SkinLibrary::default();
        let mut manager = TaskManager::default();
        let order = |manager: &TaskManager| {
            manager
                .visible_pets(&config, &library)
                .into_iter()
                .map(|pet| (pet.id, pet.task.map(|task| task.task_id)))
                .collect::<Vec<_>>()
        };
        for (id, agent) in [
            ("c1", "codex"),
            ("c2", "codex"),
            ("a1", "antigravity"),
            ("a2", "antigravity"),
            ("c3", "codex"),
            ("c4", "codex"),
        ] {
            let mut next = task(id, TaskState::Work);
            next.agent_id = agent.into();
            assert!(manager.apply(next, &config, &library));
            if id == "c2" {
                assert_eq!(
                    order(&manager)
                        .iter()
                        .map(|(id, _)| id.as_str())
                        .collect::<Vec<_>>(),
                    ["slot-codex-0", "slot-antigravity-0", "clone-c2"]
                );
            }
        }
        let ids = |manager: &TaskManager| {
            order(manager)
                .into_iter()
                .map(|(id, _)| id)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(&manager),
            [
                "slot-codex-0",
                "slot-antigravity-0",
                "clone-c2",
                "clone-a2",
                "clone-c3"
            ]
        );
        let visible = manager.visible_pets(&config, &library);
        assert_eq!((visible[4].badge, visible[4].overflow_count), (Some(3), 1));
        assert!(manager.swap_tasks("c2", "a2"));
        assert!(!manager.swap_tasks("c1", "a2"));
        assert!(!manager.swap_tasks("c1", "a1"));
        assert!(manager.swap_tasks("c1", "c2"));
        assert_eq!(order(&manager)[0].1.as_deref(), Some("c2"));
        assert_eq!(
            ids(&manager),
            [
                "slot-codex-0",
                "slot-antigravity-0",
                "clone-a2",
                "clone-c1",
                "clone-c3"
            ]
        );
        assert!(manager.remove("c2"));
        assert_eq!(order(&manager)[0].1.as_deref(), Some("c1"));
        assert_eq!(
            ids(&manager),
            [
                "slot-codex-0",
                "slot-antigravity-0",
                "clone-a2",
                "clone-c3",
                "clone-c4"
            ]
        );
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
    #[test]
    fn swapping_visible_clones_across_an_overflow_entry_preserves_admission() {
        let config = Config {
            max_pets: 2,
            ..Config::default()
        };
        let library = SkinLibrary::default();
        let mut manager = TaskManager::default();
        for (id, agent) in [
            ("c1", "codex"),
            ("c2", "codex"),
            ("c3", "codex"),
            ("a1", "antigravity"),
            ("a2", "antigravity"),
        ] {
            let mut next = task(id, TaskState::Work);
            next.agent_id = agent.into();
            manager.apply(next, &config, &library);
        }
        let visible = |manager: &TaskManager| {
            manager
                .visible_pets(&config, &library)
                .into_iter()
                .map(|pet| (pet.task.unwrap().task_id, pet.overflow_count))
                .collect::<Vec<_>>()
        };
        let expected = |ids: [&str; 4]| {
            ids.into_iter()
                .enumerate()
                .map(|(i, id)| (id.to_owned(), usize::from(i == 3)))
                .collect::<Vec<_>>()
        };
        assert!(manager.swap_tasks("c2", "a2"));
        assert_eq!(visible(&manager), expected(["a1", "c1", "a2", "c2"]));
        assert!(manager.swap_tasks("c1", "c2"));
        assert_eq!(visible(&manager), expected(["a1", "c2", "a2", "c1"]));
    }
}
