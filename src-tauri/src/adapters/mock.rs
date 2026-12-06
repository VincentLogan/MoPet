use serde::Deserialize;
use std::collections::VecDeque;

use crate::platform::WindowHint;
use crate::state::{now_ms, Task, TaskManager, TaskState};

use super::{AdapterEvent, AgentAdapter};

const PREFIX: &str = "mock-";

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MockAction {
    Spawn,
    Wait,
    Resume,
    Complete,
    Clear,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockRequest {
    pub action: MockAction,
    pub agent_id: Option<String>,
    pub task_id: Option<String>,
    pub window_hint: Option<WindowHint>,
}

#[derive(Default)]
pub struct MockAdapter {
    sequence: usize,
    pending: VecDeque<AdapterEvent>,
}

impl MockAdapter {
    pub fn submit(&mut self, request: MockRequest, tasks: &TaskManager) -> Result<(), String> {
        let agent_id = request.agent_id.as_deref();
        let is_selected_mock = |task: &&Task| {
            task.task_id.starts_with(PREFIX)
                && agent_id.is_none_or(|id| task.agent_id == id)
                && request
                    .task_id
                    .as_ref()
                    .is_none_or(|id| task.task_id == *id)
        };
        let now = now_ms();
        match request.action {
            MockAction::Spawn => {
                let agent_id = agent_id.unwrap_or("antigravity");
                let (source, title) = match agent_id {
                    "antigravity" => ("desktop", "验证 X11 窗口聚焦与多任务分身"),
                    "codex" => ("cli", "验证本地编译与回归测试"),
                    _ => return Err("此轮模拟任务支持 Antigravity 和 Codex".into()),
                };
                self.sequence += 1;
                let sequence = self.sequence;
                self.pending.push_back(AdapterEvent::Upsert(Box::new(Task {
                    task_id: format!("{PREFIX}{agent_id}-{sequence}"),
                    agent_id: agent_id.into(),
                    source: source.into(),
                    state: TaskState::Work,
                    title: format!("{title} #{sequence}"),
                    project_name: "MoPet".into(),
                    started_at: now,
                    duration_sec: 0,
                    context_pct: Some(18 + (sequence % 45) as u8),
                    window_hint: request.window_hint,
                    updated_at: now,
                })));
            }
            MockAction::Clear => {
                self.pending.extend(
                    tasks
                        .tasks()
                        .filter(is_selected_mock)
                        .map(|task| AdapterEvent::Remove(task.task_id.clone())),
                );
            }
            action => {
                let mut task = tasks
                    .tasks()
                    .rev()
                    .filter(is_selected_mock)
                    .find(|task| task.state != TaskState::Grin)
                    .cloned()
                    .ok_or_else(|| "暂无可更新的模拟任务".to_owned())?;
                task.duration_sec = task.duration_at(now);
                task.updated_at = now;
                task.state = match action {
                    MockAction::Wait => TaskState::Wait,
                    MockAction::Resume => TaskState::Work,
                    MockAction::Complete => TaskState::Grin,
                    MockAction::Spawn | MockAction::Clear => unreachable!(),
                };
                if let Some(hint) = request.window_hint {
                    task.window_hint = Some(hint);
                }
                self.pending.push_back(AdapterEvent::Upsert(Box::new(task)));
            }
        }
        Ok(())
    }
}

impl AgentAdapter for MockAdapter {
    fn next_event(&mut self) -> Option<AdapterEvent> {
        self.pending.pop_front()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Config, skins::SkinLibrary};

    #[test]
    fn target_hint_survives_wait_and_completion() {
        let config = Config::default();
        let skins = SkinLibrary::default();
        let mut tasks = TaskManager::default();
        let mut mock = MockAdapter::default();
        mock.submit(
            MockRequest {
                action: MockAction::Spawn,
                agent_id: Some("codex".into()),
                task_id: None,
                window_hint: Some(WindowHint {
                    pid: Some(77),
                    ..WindowHint::default()
                }),
            },
            &tasks,
        )
        .unwrap();
        let Some(AdapterEvent::Upsert(task)) = mock.next_event() else {
            panic!("spawn must publish a task");
        };
        let task_id = task.task_id.clone();
        assert!(tasks.apply(*task, &config, &skins));

        for (action, expected) in [
            (MockAction::Wait, TaskState::Wait),
            (MockAction::Complete, TaskState::Grin),
        ] {
            mock.submit(
                MockRequest {
                    action,
                    agent_id: None,
                    task_id: Some(task_id.clone()),
                    window_hint: None,
                },
                &tasks,
            )
            .unwrap();
            let Some(AdapterEvent::Upsert(task)) = mock.next_event() else {
                panic!("status change must publish a task");
            };
            assert_eq!(task.state, expected);
            assert_eq!(
                task.window_hint.as_ref().and_then(|hint| hint.pid),
                Some(77)
            );
            assert!(tasks.apply(*task, &config, &skins));
        }
    }
}
