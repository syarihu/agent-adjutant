//! A task the dashboard was handed, as a record that outlives the message announcing it.
//!
//! The message in the inbox is the *notification* — it is read once and acked, and after
//! that the hub has no way to say what became of the thing. The record is what the board
//! reads: one file per task, rewritten in place as the work moves. Both are derived from
//! this module so that only one of them is authored: `render_request` builds the message
//! body out of the same struct the file holds, rather than a second description of a task
//! kept in step by hand.
//!
//! Reads take a state root and a hub's slug, so the board can read every hub's records;
//! writes take the `Context` of the hub they are for and find `tasks/<slug>/` under its state
//! directory. Nothing outside this module builds that path or takes the record's lock.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

mod check_merge;
mod check_pr_base;
mod checkpoint;
mod codex_usage;
mod collect;
mod create;
mod edit;
mod exists;
mod fetch_issue;
mod find_branch_prs;
mod get;
mod github;
mod hand_over;
mod known_title;
mod list;
mod model;
mod move_agent;
mod named_reviewer;
mod next;
mod note_gate_answered;
mod note_persona;
mod note_worked_by;
mod nudge;
mod pick_review_engine;
mod read_issue_parents;
mod read_started_issue;
mod refresh;
mod remove;
mod reviewer_in_force;
mod store;
mod taken_over;
mod update;
mod write_brief;
mod write_checkpoint;

pub use check_merge::*;
pub use check_pr_base::*;
pub use checkpoint::*;
pub use codex_usage::*;
pub use collect::*;
pub use create::*;
pub use edit::*;
pub use exists::*;
pub use fetch_issue::*;
pub use find_branch_prs::*;
pub use get::*;
pub use github::*;
pub use hand_over::*;
pub use known_title::*;
pub use list::*;
pub use model::*;
pub use move_agent::*;
pub use named_reviewer::*;
pub use next::*;
pub use note_gate_answered::*;
pub use note_persona::*;
pub use note_worked_by::*;
pub use nudge::*;
pub use pick_review_engine::*;
pub use read_issue_parents::*;
pub use read_started_issue::*;
pub use refresh::*;
pub use remove::*;
pub use reviewer_in_force::*;
pub(crate) use taken_over::TAKEN_OVER_JULES;
pub use update::*;
pub use write_brief::*;
pub use write_checkpoint::*;
// The board's fixture in src/board/tests.rs writes a record by hand.
#[cfg(test)]
pub(crate) use store::dir;

#[cfg(test)]
mod tests;
