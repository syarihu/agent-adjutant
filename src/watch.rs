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
//! A watch has one of two roles (`Role`). The above is the watch for issues. One that receives pull
//! requests is set up, confirmed and polled in the same way, with its records in a directory of
//! their own: `fetch_prs` reads the open pull requests its query finds, the hub judges each, and
//! `decide_pr` and `deliver_prs` put what fits on the person's 「レビュー」 list (an `others`
//! record). It writes nothing to GitHub, and starts nothing unless the watch says so
//! (`Watch::start_worker`): then `start_prs` has each one taken over with a worker that waits.
//!
//! Names `infra`, `kernel`, `registry`, `task` and `others`. `store` is private: nothing else builds the
//! paths under `watch/` or takes the locks there.

mod add;
mod advance;
mod candidates;
mod check;
mod confirm;
mod counts;
mod decide;
mod decide_pr;
mod deliver_prs;
mod edit;
mod fetch;
mod fetch_prs;
mod github;
mod items;
mod list;
mod model;
mod poll;
mod pr_candidates;
mod pr_items;
mod pr_worker;
mod propose_query;
mod record;
mod remove;
mod set_query;
mod show;
mod show_prs;
mod start;
mod start_prs;
mod stop;
mod store;
mod visibility;

pub use add::*;
pub use advance::*;
pub use candidates::*;
pub use confirm::*;
pub use decide::*;
pub use decide_pr::*;
pub use deliver_prs::*;
pub use edit::*;
pub use fetch::*;
pub use fetch_prs::*;
pub use items::*;
pub use list::*;
pub use model::*;
pub use poll::*;
pub use pr_candidates::*;
pub use pr_items::*;
pub use pr_worker::*;
pub use propose_query::*;
pub use record::*;
pub use remove::*;
pub use set_query::*;
pub use show::*;
pub use show_prs::*;
pub use start::*;
pub use start_prs::*;
pub use stop::*;
pub use store::Unreadable;
pub use visibility::*;

#[cfg(test)]
mod tests;
