//! The PRs that asked for your review, as the page reads them.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;

use crate::infra::clock::now_secs;
use crate::kernel::identity::review_hub_at;
use crate::lifecycle::hub::{hub_record_agent, hub_startable};
use crate::others::{LastSync, MAX_READING, Record, last_sync, list, pr_of, record, task_prs};
use crate::registry::{self, Context};
use crate::task::Status;
use crate::watch::{PrWorker, pr_worker};

/// The document `GET /api/others` sends.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OthersState {
    pub now: i64,
    /// `None` before the first sync.
    pub last_sync: Option<LastSync>,
    pub records: Vec<Record>,
    /// The workers of the received PRs of `records`, by record id: only those a watch started, or has
    /// a reason not to have started.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub workers: BTreeMap<String, ReceivedWorker>,
    /// The code-review hub, whose row comes first in the list. Always there on the resident.
    pub hub: Option<ReviewHub>,
}

/// The worker of a received PR, or why it has none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceivedWorker {
    /// The slug of the hub the PR was received for.
    pub board: String,
    /// The task the watch made for it: where its worker is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// Where the start stands, when there is no such task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<PrWorker>,
}

/// The code-review hub as its row shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewHub {
    /// `running` or `stopped`.
    pub state: &'static str,
    pub slug: String,
    /// The saved session of the hub, when it has one.
    pub session_id: Option<String>,
    /// Reads being made now.
    pub running: usize,
    /// Reads waiting for a place.
    pub queued: usize,
    /// How many may be made at once.
    pub max: usize,
    /// Whether the board may start the hub: it is stopped, and the terminal is one a hub can be
    /// opened in.
    pub startable: bool,
    /// Whether the board may stop the hub: it is running, and the terminal is one the board can
    /// close its pane in.
    pub stoppable: bool,
    /// Whether a read can be started now: the hub is running, and the terminal is one a reader
    /// can be opened in (`terminal.preset` is tmux). A running hub with another terminal is not
    /// `startable` either way, and answers `request` with `not-startable`.
    pub can_read: bool,
    /// The name and icon of the hub while persona mode is on and the hub holds one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub persona: Option<super::persona::PersonaCard>,
    /// The agent the hub is on, or had last.
    pub current_agent: Option<String>,
    /// The other agents it could be moved to.
    pub agents: Vec<String>,
    /// Whether it can be moved now; `move_why` says why not.
    pub can_move: bool,
    pub move_why: Option<String>,
}

/// Read-only: a sync is the only thing that writes these records. The hub's state is a read
/// too.
///
/// A task's PR that nobody requested of you is left out of `records`, which is the list; its
/// reader still counts in `hub`, which says what the hub is doing. So is a received PR that a
/// task of this machine has by now (it was taken over, say): the board shows it as the task's. One
/// whose task a watch made by itself stays, with that task in `workers`.
pub fn others(root: &Path) -> OthersState {
    let all = list(root);
    let hub = Some(review_hub(root, &all));
    let records = on_list(root, all);
    OthersState {
        now: now_secs(),
        last_sync: last_sync(root),
        workers: workers_of(root, &records),
        records,
        hub,
    }
}

/// The workers of the received ones of `records`. The task is looked for first, since it outlives the
/// watch that made it. What cannot be read is left out: the PR is listed all the same.
fn workers_of(root: &Path, records: &[Record]) -> BTreeMap<String, ReceivedWorker> {
    let mut tasks: BTreeMap<&str, BTreeMap<String, (String, bool)>> = BTreeMap::new();
    let mut workers = BTreeMap::new();
    for record in records {
        let Some(received) = &record.received else {
            continue;
        };
        let board = received.board.as_str();
        let made = tasks
            .entry(board)
            .or_insert_with(|| tasks_of_watch(root, board));
        let start = pr_worker(root, board, &record.repo, record.number)
            .ok()
            .flatten();
        let task = made
            .get(&record.id)
            // A queued one has a worker to go back to when it was started before (a restart found no
            // slot, say); else it is what a start that did not go through left behind.
            .filter(|(_, queued)| !queued || matches!(start, None | Some(PrWorker::Started { .. })))
            .map(|(id, _)| id.clone());
        // Of a start whose task is gone or finished nothing is left to say.
        let start = start.filter(|s| task.is_none() && !matches!(s, PrWorker::Started { .. }));
        if task.is_some() || start.is_some() {
            workers.insert(
                record.id.clone(),
                ReceivedWorker {
                    board: board.to_string(),
                    task,
                    start,
                },
            );
        }
    }
    workers
}

/// The tasks a watch of hub `slug` made that may have a worker, by the id of their PR, each with whether
/// it is queued. Not one left in the backlog by a server that died on the way, nor one that is finished or
/// whose worktree is gone: its PR can be taken over again.
fn tasks_of_watch(root: &Path, slug: &str) -> BTreeMap<String, (String, bool)> {
    crate::task::list(root, slug)
        .into_iter()
        .filter(|task| task.is_by_watch())
        .filter(|task| {
            matches!(
                task.status,
                Status::Queued | Status::Dispatched | Status::Pr
            ) && !task
                .worktree
                .as_deref()
                .is_some_and(|w| matches!(Path::new(w).try_exists(), Ok(false)))
        })
        .filter_map(|task| {
            let pr = pr_of(&task.taken_over.as_ref()?.pr)?;
            let queued = task.status == Status::Queued;
            Some((format!("{}#{}", pr.nwo(), pr.number), (task.id, queued)))
        })
        .collect()
}

/// The records of `all` that 「レビュー」 lists.
pub(crate) fn on_list(root: &Path, all: Vec<Record>) -> Vec<Record> {
    // The task records are read only when there is a received PR to compare with them.
    let own = if all.iter().any(Record::is_received) {
        task_prs(root)
    } else {
        Default::default()
    };
    all.into_iter()
        .filter(Record::on_review_list)
        .filter(|r| !(r.is_received() && own.contains(&r.id)))
        .collect()
}

fn review_hub(root: &Path, records: &[Record]) -> ReviewHub {
    let info = review_hub_at(root);
    let count = |status: &str| {
        records
            .iter()
            .filter(|r| r.ai.as_ref().is_some_and(|ai| ai.status == status))
            .count()
    };
    let up = registry::hub_status(root, &info.slug, &info.hub_name).present;
    // A config that cannot be read is a terminal nothing can be opened in.
    let ctx = registry::review_context(root).ok();
    let tmux = ctx
        .as_ref()
        .is_some_and(|ctx| hub_startable(&ctx.settings.terminal));
    let moving = move_of(root, &info.slug, ctx.as_ref(), tmux);
    let startable = !up && tmux;
    let persona = registry::read_machine_personas(root)
        .of(&registry::persona_hub_owner(&info.slug))
        .map(super::persona::PersonaCard::of);
    ReviewHub {
        persona,
        state: if up { "running" } else { "stopped" },
        session_id: registry::hub_session(root, &info.slug).map(|saved| saved.session_id),
        slug: info.slug,
        running: count("running"),
        queued: count("queued"),
        max: MAX_READING,
        startable,
        stoppable: up && tmux,
        can_read: up && tmux,
        current_agent: moving.current,
        agents: moving.agents,
        can_move: moving.why.is_none(),
        move_why: moving.why,
    }
}

struct ReviewHubMove {
    current: Option<String>,
    agents: Vec<String>,
    why: Option<String>,
}

fn move_of(root: &Path, slug: &str, ctx: Option<&Context>, tmux: bool) -> ReviewHubMove {
    let record = match registry::read_hub_record(root, slug) {
        registry::Recorded::Found(record) => Ok(Some(record)),
        registry::Recorded::Absent => Ok(None),
        registry::Recorded::Unreadable => Err(registry::hub_cannot_tell(root, slug)),
    };
    let current = match record.as_ref() {
        Ok(Some(record)) => hub_record_agent(record).map(str::to_string),
        _ => registry::hub_session(root, slug).and_then(|saved| {
            saved
                .agent_name()
                .or_else(|| saved.agent())
                .map(str::to_string)
        }),
    };
    let agents = ctx.map_or_else(Vec::new, |ctx| {
        super::hub_note::move_targets(&ctx.settings, current.as_deref())
    });
    let why = if !tmux {
        Some("starting a hub from the board needs terminal.preset \"tmux\"".to_string())
    } else if let Err(why) = &record {
        Some(why.clone())
    } else if let Some(why) = ctx.and_then(|ctx| ctx.settings.roles.unreadable.clone()) {
        Some(why)
    } else if agents.is_empty() {
        Some("no other agent can be a hub".to_string())
    } else {
        None
    };
    ReviewHubMove {
        current,
        agents,
        why,
    }
}

/// The read-through of a task's PR, as `GET /api/tasks/<id>/ai` sends it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRead {
    /// The task's PR as `owner/repo#N`; `None` when the task has none, or one this cannot read.
    pub pr: Option<String>,
    /// The PR's record: `None` when it was never asked to be read and is not on the list either.
    /// Found through the task's current PR, so a task that gets another PR shows that one's.
    pub record: Option<Record>,
    /// The code-review hub: whether a read can be asked for now, and how busy its places are.
    pub hub: ReviewHub,
}

/// What the task `task_id` of the hub `ctx` is for has of a read: its PR, the record of it (whether
/// the record is linked to the task or only requested of you) and the hub. Read-only. Takes the
/// `Context` and not a root and a slug only because a task's bare `#N` is read against its
/// repository's origin.
pub fn task_read(ctx: &Context, task_id: &str) -> Result<TaskRead, String> {
    let root = &ctx.state;
    let task = crate::task::get(root, &ctx.repo.slug, task_id)?;
    let pr = crate::task::pr_refs(ctx, std::slice::from_ref(&task))
        .into_iter()
        .next()
        .flatten()
        // The records are keyed by owner and repository only: a PR on another host would find another's.
        .filter(|pr| pr.host == "github.com");
    let record = match &pr {
        Some(pr) => record(root, pr)?,
        None => None,
    };
    Ok(TaskRead {
        pr: pr.as_ref().map(|pr| format!("{}#{}", pr.nwo(), pr.number)),
        record,
        hub: review_hub(root, &list(root)),
    })
}
