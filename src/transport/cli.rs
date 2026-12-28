//! The command line: read the arguments clap parsed, call an operation, print what came back.
//! Each file is one command or a family of them; `run` takes the parsed arguments apart and
//! calls them.

use serde_json::{Value, json};
use std::io::Read;

use crate::infra::ide;
use crate::infra::notify;
use crate::infra::terminal::{self, SpawnRequest};
use crate::kernel::config::Settings;
use crate::kernel::identity;
use crate::mail::{self, HubSays, Message, NotWoken, Reached, deliver_from_worker, tell_from_hub};
use crate::registry::{self, Context, context, context_as, context_without_hub, resolve};
use crate::transport::wording::wake_note_sentence;

mod agent_sessions;
mod args;
mod close;
mod collect;
mod config;
mod delivery;
mod emulator;
mod gate;
mod hook;
mod hub;
mod hub_note;
mod ide_title_notify;
mod jules;
mod personas;
mod pr;
mod review;
mod review_engine;
mod run;
mod serve;
mod server;
mod setup;
mod skill_outbox;
mod stdin;
mod task;
mod tell;
pub mod tmux;
mod watch;
mod worker;
pub mod worktree;

pub use agent_sessions::run as agent_sessions;
pub use close::close;
use config::settings_for;
pub use config::{hub_name, show_config};
pub use delivery::{pending, send};
pub use gate::{
    answer_cmd as gate_answer, close_cmd as gate_close, list as gate_list, open_cmd as gate_open,
    show as gate_show,
};
pub use hook::hook;
use hub::{ago, print_performed};
pub use hub::{hub, hub_close, hub_stop};
pub use hub_note::{ack as hub_note_ack, show as hub_note_show, write as hub_note_write};
pub use ide_title_notify::{notify_user, open_ide, set_title, worktree_path};
pub use jules::{
    findings_cmd as jules_findings_cmd, hand_over_cmd as jules_hand_over_cmd,
    prepare_cmd as jules_prepare_cmd, relay_cmd as jules_relay_cmd, show as jules_show,
    start as jules_start,
};
pub use personas::personas;
pub use review::{
    review_check, review_context, review_fail, review_request, review_run, review_say,
    review_settle, review_submit,
};
pub use review_engine::run as review_engine;
pub use run::run;
pub use serve::serve;
pub use server::{server_restart, server_start, server_status, server_stop};
pub use setup::setup;
pub use skill_outbox::{outbox, skill};
use stdin::{chat_line_beside_body, dash_is_stdin, read_body, read_chat_line};
pub use task::{
    add as task_add, brief as task_brief, checkpoint_cmd as task_checkpoint_cmd,
    fetch_issue_cmd as task_fetch_issue_cmd, list as task_list, next_cmd as task_next,
    park_cmd as task_park, refresh_cmd as task_refresh_cmd, show as task_show,
    start_cmd as task_start, unpark_cmd as task_unpark, update_cmd as task_update,
};
pub use tell::tell;
pub use worker::{focus, phase, spawn, work, worker};
