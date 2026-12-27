//! The code-review hub's readers: asking for a read, starting the readers that are next in line,
//! running one, taking its hand-in and passing its word to the hub. One file per operation; the records and the queue
//! rules are `others`'s, and this module is the part that starts processes.

mod close_ended_pr_readers;
mod close_idle_readers;
mod close_reader;
mod close_readers;
mod close_task_readers;
mod collect_reads;
mod dispatch;
mod fail;
mod launch_reader;
mod request;
mod request_for_task;
mod run_reader;
mod say;
mod settle_reader;
mod stop_reader;
mod submit;
#[cfg(test)]
mod tests;

pub use close_ended_pr_readers::*;
pub use close_idle_readers::*;
pub use close_reader::*;
pub use close_readers::*;
pub use close_task_readers::*;
pub(crate) use collect_reads::*;
pub use dispatch::*;
pub use fail::*;
pub use launch_reader::*;
pub use request::*;
pub use request_for_task::*;
pub use run_reader::*;
pub use say::*;
pub use settle_reader::*;
pub use stop_reader::*;
pub use submit::*;
