//! The board: the server that answers the page, the read model it answers from, the jobs it
//! runs in the background beside answering requests, and the operations a person runs from
//! it. Names `infra`, `kernel`, `registry`, `mail`, `task`, `gate`, `jules`, `others`, `watch` and
//! `lifecycle`, and nothing above them.
//!
//! The dashboard is not a second coordination system. Every button on it ends in something
//! this binary could already do: a task handed over becomes a `request` in the hub's inbox
//! and a poke on its tab, exactly as `adj send` would. What the server adds is a view of
//! state that until now could only be read one `adj` invocation at a time, and a place to
//! put the questions a worker used to have to ask into a tab nobody was watching.
//!
//! It holds two clocks: the poll that keeps the cards' pull requests up to date, in the
//! resident server only (`jobs::pr_poll`), and the sweep that every two seconds closes the
//! gates whose worker has visibly moved on (`jobs::sweep_gates`), in every board, whether the
//! resident serves it, `adj serve` does or a hub does. Anything else moves because a request
//! arrived. `/api/state` neither asks GitHub nor writes, since the page polls it every couple
//! of seconds.

#[cfg(unix)]
pub mod emulator;
pub mod hub;
pub mod jobs;
pub mod personas;
pub mod phone;
pub mod review;
pub mod session;
pub mod view;
pub mod watch_actions;
pub mod watch_signal;
pub mod worktree;

mod ask_resident;
mod check_agent;
mod check_machine;
mod daemon;
mod dedicated;
mod last_lines;
mod model;
mod record_cache;
mod resident;
mod server;
mod start_pr_worker;
#[cfg(test)]
mod tests;
mod token;
mod url;
mod worktree_diffs;

pub use ask_resident::*;
pub use check_agent::*;
pub use check_machine::*;
pub use daemon::*;
pub use dedicated::*;
pub use last_lines::*;
pub use model::*;
pub use record_cache::*;
pub use resident::*;
pub use server::*;
pub use start_pr_worker::*;
pub use token::*;
pub use url::*;
pub use worktree_diffs::*;
