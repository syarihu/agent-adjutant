//! The Android emulators of this machine: which there are and which AVDs, and starting, stopping
//! and forgetting them. What the board's emulator panel runs; `transport::board_http` words the
//! outcomes as HTTP.
//!
//! Where the operations look (the emulators' directory, the AVDs, the emulator program and the
//! logs) is an `Env`, and the starts under way and the ones that failed are kept per process in
//! `LAUNCHES`. Unix only, as the emulators' discovery and starting an AVD are.

mod dismiss;
mod env;
mod launch;
mod list;
mod stop;

pub use dismiss::*;
pub use env::*;
pub use launch::*;
pub use list::*;
pub use stop::*;
