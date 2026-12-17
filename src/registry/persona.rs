//! Persona mode: a name and an icon for each session, kept by the machine.
//!
//! A persona is only a label the board shows and agents may use when they write to each other.
//! It never addresses anything: routing stays by worktree and hub id. The assignments are one
//! record of the machine (`personas.json`), not one per hub, because an item of the pool is
//! given to one owner at a time across every repository, so these operations take a state root
//! (as `others` does) and not a `Context`.
//!
//! An owner is an opaque string to this module. The callers build them (`task:<board>/<id>`,
//! `hub:<slug>`, `worker:<hex>`), and an owner is never a worktree path or a name, which change
//! under it. Pool items are `builtin:<n>` or `file:<name>`.

use super::*;

mod asker;
mod custom;
mod eligible;
mod ensure;
mod icon;
mod idle;
mod machine;
mod owner;
mod pool;
mod read;
mod record;
mod rekey;
mod release;
mod retain;
mod round_lock;
mod set_enabled;
mod state;

// What the callers use is the `*_machine_*` forms; the ones that take the folder are for the tests.
pub use asker::*;
pub use eligible::*;
pub use ensure::Written;
#[cfg(test)]
pub use ensure::*;
#[cfg(test)]
pub use icon::*;
pub use idle::*;
pub use machine::*;
pub use owner::*;
pub use pool::*;
pub use read::*;
#[cfg(test)]
pub use record::*;
pub use rekey::*;
pub use release::*;
pub use retain::*;
pub use round_lock::*;
pub use set_enabled::*;

#[cfg(test)]
mod tests;
