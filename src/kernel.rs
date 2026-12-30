//! The core of adjutant: configuration, repository identity, worktree git state, prompts,
//! the runner and the brief.

pub mod agent_hooks;
pub mod agents;
pub mod base_branch;
pub mod brief;
pub mod config;
pub mod identity;
pub mod prompts;
pub mod runner;
pub mod taken_over;
pub mod worktree_diff;
pub mod worktree_hooks;
pub mod worktree_state;
