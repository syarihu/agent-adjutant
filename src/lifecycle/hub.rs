//! The hub's lifecycle: starting it in a tab or from the board, planning, claiming and
//! exec'ing its launch, reopening a saved session, bringing its tab to the front, stopping
//! it, and closing it once it can be.

mod await_moved_hub;
mod cancel_hub_note;
mod claim_launch;
mod close;
mod ensure_home;
mod exec_launch;
mod focus;
mod follow_hub_note;
mod hub_agent;
#[cfg(test)]
mod hub_note_tests;
mod move_hub;
#[cfg(test)]
mod move_hub_tests;
mod plan_launch;
mod request_hub_note;
mod resume;
mod start;
mod stop;
#[cfg(test)]
mod tests;

pub use await_moved_hub::*;
pub use cancel_hub_note::*;
pub use claim_launch::*;
pub use close::*;
pub use ensure_home::*;
pub use exec_launch::*;
pub use focus::*;
pub use follow_hub_note::*;
pub use hub_agent::*;
pub use move_hub::*;
pub use plan_launch::*;
pub use request_hub_note::*;
pub use resume::*;
pub use start::*;
pub use stop::*;
