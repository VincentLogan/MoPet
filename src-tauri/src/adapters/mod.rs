use crate::state::Task;

pub mod antigravity;
pub mod codex;
pub mod logs;
pub mod mock;

pub enum AdapterEvent {
    Upsert(Box<Task>),
    Remove(String),
}

pub trait AgentAdapter {
    /// Returns the next normalized task update, or None until new input is available.
    fn next_event(&mut self) -> Option<AdapterEvent>;
}
