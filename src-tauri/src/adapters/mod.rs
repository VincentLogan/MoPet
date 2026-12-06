use crate::state::Task;

pub mod antigravity;
pub mod claude;
pub mod codex;
pub mod deepseek;
pub mod logs;
pub mod mock;
mod zstd_frames;

pub enum AdapterEvent {
    Upsert(Box<Task>),
    Remove(String),
}

pub trait AgentAdapter {
    /// Returns the next normalized task update, or None until new input is available.
    fn next_event(&mut self) -> Option<AdapterEvent>;
}
