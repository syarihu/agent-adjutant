//! PRs other people asked you to review, and PRs of your own tasks that a read-through was asked
//! for, and PRs a watch of this machine received: one record per PR under `others/`, the sync that reads them, the state derived from them,
//! and the read-through a reader makes of each (the queue of readers, what they hand in, the
//! material they read). Reads and writes take the state root: these records are the person's, not
//! a hub's.
//!
//! Names `infra`, `kernel`, `registry` and `task`. `store` is private: nothing else builds the
//! paths under `others/` or takes the locks there.

mod check_read;
mod claim_reads;
mod close_read;
mod diff_get;
mod drafts;
mod drafts_get;
mod fail_read;
mod github;
mod list;
mod mark_looked;
mod model;
mod note_reader;
mod open_reader;
mod pr_of;
mod push_pending;
mod read_context;
mod read_stage;
mod read_through;
mod read_through_get;
mod reader_dir;
mod reap_reads;
mod receive_prs;
mod record_get;
mod request_read;
mod save_drafts;
mod scope;
mod store;
mod submit_read;
mod sync;
mod take_over_read;
mod task_prs;
mod track_task_pr;

pub use check_read::*;
pub use claim_reads::*;
pub use close_read::*;
pub use diff_get::*;
pub use drafts::{Source, StoredDrafts};
pub use drafts_get::*;
pub use fail_read::*;
pub(crate) use github::Gh;
pub use list::*;
pub use mark_looked::*;
pub use model::*;
pub use note_reader::*;
pub use open_reader::*;
pub use pr_of::*;
pub use push_pending::*;
pub use read_context::*;
pub use read_stage::*;
#[cfg(test)]
pub(crate) use read_through::{Category, Outcome as ReadOutcome};
pub use read_through::{MAX_READ_BYTES, Side};
pub use read_through_get::*;
pub use reader_dir::*;
pub use reap_reads::*;
pub use receive_prs::*;
pub use record_get::*;
pub use request_read::*;
pub use save_drafts::*;
pub use submit_read::*;
pub use sync::*;
pub use take_over_read::*;
pub use task_prs::*;
pub use track_task_pr::TrackError;
pub(crate) use track_task_pr::*;

#[cfg(test)]
mod pending_tests;
#[cfg(test)]
mod review_tests;
#[cfg(test)]
mod tests;
