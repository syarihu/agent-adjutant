//! The per-repository watch: a person's description of the issues a repository's tasks may be
//! picked up from, kept with what was found, judged and decided about each. Reads take a state
//! root and a hub's slug; writes take the `Context` of the hub the watch is for.
//!
//! An issue is text written by strangers. `fetch` reads the open issues a GitHub search query
//! finds, runs the safety checks over each (who wrote it, who commented, whether the repository
//! is public) and freezes the text it checked; the hub judges what passed and `decide` records
//! `take` or `skip`; `advance` claims a taken issue on GitHub (by assigning it to the account `gh` is logged in as; the watch writes no comment) and starts a picked-up task from the
//! frozen text through `task::create`. The hub never starts one from text it did not check.
//!
//! A watch also keeps what its polling last found (`poll.json`: when, how the repository
//! looked, what the search found, which candidates the hub was told about). `candidates` lists
//! the issues waiting for the hub's judgement from the records alone, and `propose_query` and
//! `confirm` are how a query the hub made becomes the one that runs. `remove` stops a watch and
//! deletes it with its records, leaving the tasks it picked up and the generation it had reached
//! (so a watch added again never matches what was judged under the old one).
//!
//! Names `infra`, `kernel`, `registry` and `task`. `store` is private: nothing else builds the
//! paths under `watch/` or takes the locks there.

mod add;
mod advance;
mod candidates;
mod check;
mod confirm;
mod counts;
mod decide;
mod edit;
mod fetch;
mod github;
mod items;
mod list;
mod model;
mod poll;
mod propose_query;
mod record;
mod remove;
mod set_query;
mod show;
mod start;
mod stop;
mod store;
mod visibility;

pub use add::*;
pub use advance::*;
pub use candidates::*;
pub use confirm::*;
pub use decide::*;
pub use edit::*;
pub use fetch::*;
pub use items::*;
pub use list::*;
pub use model::*;
pub use poll::*;
pub use propose_query::*;
pub use record::*;
pub use remove::*;
pub use set_query::*;
pub use show::*;
pub use start::*;
pub use stop::*;
pub use store::Unreadable;
pub use visibility::*;

#[cfg(test)]
mod tests;
