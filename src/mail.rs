//! The mail between a hub and its workers: the inbox a hub reads and the outbox a worker
//! reads, delivering into either and waking whoever is on the other end, the hubs of a
//! repository with the newest messages waiting for each, and reading an agent's screen before
//! typing into it. Also the log of what passed between a hub and its workers while persona mode
//! is on, which the board's chat view shows.
//!
//! Names `infra`, `kernel` and `registry` and nothing else. `store` is private: where the inbox
//! and the outbox are on disk is this module's own. The transports read the inbox through
//! `pending` and the outbox through `read_outbox`, and neither hands out a path to build on.
//!
//! Delivery never fails for want of a listener. A message written while the hub is down sits
//! in the same directory the running hub reads from, and is picked up when it next starts —
//! so `present: false` is information for the sender, not an error.

use std::path::{Path, PathBuf};

use crate::infra::clock::{now_secs, utc_stamp};
use crate::infra::fs::{CLAIM_ATTEMPTS, remove_if_present, stage};
use crate::registry::{
    AgentSession, Context, ProcessTable, hub_agent_session, hub_note_holds_wake, hub_program,
    hub_records, hub_session, hub_sessions_for, hub_status, hub_status_with, worker_agent_session,
    worker_hub_key, worker_program, worker_status,
};

mod ack;
mod ack_with_line;
mod clear_outbox;
mod deliver;
mod deliver_from_worker;
mod enter_phase;
mod exchange_channel;
mod hold;
mod list;
mod list_hubs;
mod log_exchange;
mod log_hand_over;
mod model;
mod peek;
mod pending;
mod read;
mod read_exchange;
mod read_outbox;
mod read_screen;
mod received;
mod send;
mod store;
mod sweep_exchanges;
mod tell;
mod tell_from_hub;

pub use ack::*;
pub use ack_with_line::*;
pub use clear_outbox::*;
pub use deliver::*;
pub use deliver_from_worker::*;
pub use enter_phase::*;
pub use exchange_channel::*;
pub use list_hubs::*;
pub use log_exchange::EXCHANGE_KEPT_SECS;
pub use log_hand_over::*;
pub use model::*;
pub use peek::*;
pub use pending::*;
pub use read::*;
pub use read_exchange::*;
pub use read_outbox::*;
pub use read_screen::*;
pub use received::*;
pub use send::*;
pub use sweep_exchanges::*;
pub use tell::*;
pub use tell_from_hub::*;

use list::list;
use store::{
    archive_dir, claim_link, exchange_dir, exchange_lock_path, exchange_path, hold, inbox_dir,
    outbox_path, put_back_abandoned,
};

#[cfg(test)]
mod tests;
