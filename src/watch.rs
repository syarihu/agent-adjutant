//! The per-repository watch: a person's description of the issues a repository's tasks may be
//! picked up from, kept with what was found, judged and decided about each. Reads take a state
//! root and a hub's slug; writes take the `Context` of the hub the watch is for.
//!
//! An issue is text written by strangers. `fetch` reads the open issues a GitHub search query
//! finds, runs the safety checks over each (who wrote it, who commented, whether the repository
//! is public) and freezes the text it checked; the hub judges what passed and `decide` records
//! `take` or `skip`; `advance` claims a taken issue on GitHub and starts a picked-up task from the
//! frozen text through `task::create`. The hub never starts one from text it did not check.
//!
//! Names `infra`, `kernel`, `registry` and `task`. `store` is private: nothing else builds the
//! paths under `watch/` or takes the locks there.

mod add;
mod advance;
mod check;
mod decide;
mod edit;
mod fetch;
mod github;
mod list;
mod model;
mod set_query;
mod show;
mod start;
mod stop;
mod store;

pub use add::*;
pub use advance::*;
pub use decide::*;
pub use edit::*;
pub use fetch::*;
pub use list::*;
pub use model::*;
pub use set_query::*;
pub use show::*;
pub use start::*;
pub use stop::*;

#[cfg(test)]
mod tests;
