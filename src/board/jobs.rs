//! What the board does by itself, beside answering requests: the poll of GitHub's
//! notifications and of the pull requests the cards hold, the parent-task titles of the hubs,
//! and what Jules says about the sessions the cards follow, the sweep that closes the gates
//! whose worker has moved on, the queue of the code-review readers (which also closes the readers
//! of finished tasks), the watch that announces a session waiting on a person, the GitHub icons
//! of the repository owners, the GitHub login of the viewer, the poll of the repository watches
//! (`watch_poll`), and the closing of the sessions that saved a checkpoint they were asked for
//! (`close_checkpointed`), and the reset of the hubs that wrote the hub note they were asked for
//! (`follow_hub_notes`).

mod branch_prs;
pub mod close_checkpointed;
pub mod follow_hub_notes;
mod hub_titles;
mod issue_parents;
mod jules_watch;
mod notifications;
mod owner_icons;
pub mod personas;
mod pr_poll;
pub mod review_queue;
pub mod sweep_gates;
mod viewer_login;
mod wait_watch;
pub mod watch_poll;

pub use hub_titles::{HubTitles, ReadNow, cached_title};
pub use jules_watch::{JulesSeen, Watch};
pub(crate) use owner_icons::valid_login;
pub use owner_icons::{OwnerIcon, OwnerIcons};
pub use pr_poll::{HOST, PollBoards, PollHealth, PrPoll};
pub use viewer_login::ViewerLogin;
pub use wait_watch::{OpenGuard, WaitWatch, target_key};
