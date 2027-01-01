//! Who is running, and where: hub and worker records, saved sessions, the agent session ledger,
//! liveness, worker slots and markers, the claim and dispatch locks, addressing, `Context`, and
//! the board address book and server record, and which client is open to ring a notification
//! (the desktop app or a board page), the queue of notices for it and where a notification goes.
//!
//! Names `infra` and `kernel` and nothing else. `store` is private: the paths and raw reads
//! behind the records are this module's own, and other modules ask through the typed reads.

use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::infra::clock::{now_secs, utc_stamp};
use crate::infra::env::HUB_ENV;
use crate::infra::fs::{
    CreateError, append_text_private, create_new_json, read_json, record_exists, remove_if_present,
    write_json, write_json_private, write_text_private_no_sync,
};
use crate::infra::paths::{default_state_dir, state_dir};
use crate::kernel::identity::current_worktree;

mod address;
mod agent_session_of;
mod agent_sessions;
mod board_record;
mod choose_role;
mod claim;
mod codex_launch;
mod context;
mod dispatch_lock;
mod hub_note;
mod keep_cleanup;
mod keep_hub_agent;
mod liveness;
mod mark_removing;
mod migrate_agent_sessions;
mod model;
mod notices;
mod notify_clients;
mod notify_dispatch;
mod persona;
mod procedure_program;
mod record_agent_event;
mod record_talk;
mod register;
mod relink;
mod remember_codex_talk;
mod saved_session;
mod session_program;
mod session_skills;
mod session_talk;
mod set_phase;
mod shows_conversation;
mod slot;
mod status;
mod store;
mod unregister;
mod whole_last_message;
mod worker_choices;

pub use address::*;
pub use agent_session_of::*;
pub use agent_sessions::*;
pub use board_record::*;
// The board's API writes through it.
#[allow(unused_imports)]
pub use choose_role::*;
pub use claim::*;
pub use context::*;
pub use dispatch_lock::*;
pub use hub_note::*;
pub use keep_cleanup::*;
pub use keep_hub_agent::*;
pub use liveness::*;
pub use mark_removing::*;
pub use migrate_agent_sessions::*;
pub use model::*;
pub use notices::*;
pub use notify_clients::*;
pub use notify_dispatch::*;
pub use persona::*;
pub use procedure_program::*;
pub use record_agent_event::*;
pub use record_talk::TalkEntry;
#[cfg(test)]
pub(crate) use record_talk::TalkKind;
pub use register::*;
pub use relink::*;
pub(crate) use remember_codex_talk::worker_talk;
pub use remember_codex_talk::{hub_talk_id, worker_talk_id};
pub use saved_session::*;
pub use session_program::*;
pub use session_skills::*;
pub use session_talk::*;
pub use set_phase::*;
pub use shows_conversation::*;
pub use slot::*;
pub use status::*;
pub use unregister::*;
pub use whole_last_message::*;
pub use worker_choices::*;

// For the tests outside `registry` that write record fixtures (the inbox tests,
// `board/tests.rs`, the watch tests).
#[cfg(test)]
pub(crate) use store::{
    boards_dir, hub_record_path, hub_session_path, starting_marker_path, worker_record_path,
};

#[cfg(test)]
mod tests;
