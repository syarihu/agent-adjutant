//! What the board does with a session beyond looking at it: reopen one that ended, restart one
//! that is running on the same conversation, open one in the person's own terminal, remove the
//! worktree of one that is finished, keep one that is finished, start one with no task, and
//! link one to a task, ask one to save its state and close, start one from the state a closed
//! one saved, and move one to another agent.
//!
//! Only the resident server serves these: each reaches outside the repository's own records,
//! and a board a hub serves lives and dies with that hub. The session a request names is looked
//! up in the board's own records, and the worktree, socket and window come from there and never
//! from the request.

mod answer_prompt;
mod checkpoint;
mod clean_up;
mod keep;
mod link;
mod move_agent;
mod open;
mod restart;
mod resume;
mod start;

pub use answer_prompt::*;
pub use checkpoint::*;
pub use clean_up::*;
pub use keep::*;
pub use link::*;
pub use move_agent::*;
pub use open::*;
pub use restart::*;
pub use resume::*;
pub use start::*;
