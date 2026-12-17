//! Persona mode across every board of the machine: who is live, handing names out to them, freeing
//! the ones of sessions that are gone, and the switch.
//!
//! The record is one for the machine (`registry`'s `personas.json`), so these read every board the
//! address book names. The page's switch (`switch_personas`) and the periodic job
//! (`jobs::personas`) are its callers. The pool comes from the machine's `personaDir` setting,
//! read in one place by the registry's `*_machine_*` operations.

mod ask;
mod assign;
mod live;
mod record;
mod sweep;
mod switch;

pub use ask::*;
pub use assign::*;
pub use live::*;
pub use record::*;
pub use sweep::*;
pub use switch::*;

#[cfg(test)]
mod tests;
