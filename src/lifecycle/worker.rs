//! A worker's lifecycle: claiming a slot and opening its tab, starting a fresh one or a
//! task's, planning, registering and exec'ing its launch, reopening a saved session, bringing
//! its tab to the front, joining a running one to a task and closing it.

mod claim_slot;
mod close;
mod close_checkpointed;
mod exec_launch;
mod finish_move;
mod focus;
mod link;
mod move_worker;
mod plan_launch;
mod predecessor;
mod register_launch;
mod request_checkpoint;
mod resume;
mod start;
mod start_from_checkpoint;
mod start_task;
#[cfg(test)]
mod tests;

pub use close::*;
pub use close_checkpointed::*;
pub use exec_launch::*;
pub use focus::*;
pub use link::*;
#[cfg(test)]
pub(crate) use move_worker::moved_or_why as moved_or_why_for_test;
pub use move_worker::*;
pub use plan_launch::*;
pub use register_launch::*;
pub use request_checkpoint::*;
pub use resume::*;
pub use start::*;
pub use start_from_checkpoint::*;
pub use start_task::*;
