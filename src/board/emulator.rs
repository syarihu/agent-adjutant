//! The Android emulators of this machine: which there are and which AVDs, and starting, stopping,
//! waiting for and forgetting them. What the board's emulator panel runs; `transport::board_http` words the
//! outcomes as HTTP, and `adj emulator` and the MCP tool word them for a command line.
//!
//! Where the operations look (the emulators' directory, the AVDs, the emulator program and the
//! logs and the claims of the starts) is an `Env`, and the starts under way and the ones that failed
//! are kept per process in `LAUNCHES`, beside the claims that let the processes see each other's. Unix only, as the emulators' discovery and starting an AVD are.

mod dismiss;
mod env;
mod launch;
mod list;
mod stop;
mod wait;

pub use dismiss::*;
pub use env::*;
pub use launch::*;
pub use list::*;
pub use stop::*;
pub use wait::*;
