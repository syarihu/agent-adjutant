//! What passed between a hub and its workers, for one session's chat view.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Serialize;

use crate::board::{Server, settings_now};
use crate::kernel::agents::{Role, default_command, without_choice};
use crate::kernel::config::Settings;
use crate::kernel::identity::{slug_for, worktrees_shared};
use crate::mail::{
    ExchangeChannel, ExchangeDir, ExchangeEntry, ExchangeEvent, exchange_channel, read_exchange,
};
use crate::registry::{
    Personas, hub_shows_conversation, persona_hub_owner, persona_owner_of_worker,
    persona_session_owner, read_machine_personas, worker_hub_key, worker_shows_conversation,
};

use super::find_session;
use super::persona::PersonaCard;

/// An entry as the page reads it. `workerPersona` and `hubPersona` are the persona keys recorded
/// when it was written, to look up in `cards`; an entry with none goes by its owner's card.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExchangeItem {
    pub seq: u64,
    pub at: i64,
    pub dir: ExchangeDir,
    pub event: ExchangeEvent,
    pub kind: String,
    pub subject: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker_persona: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hub_persona: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SessionExchange {
    pub entries: Vec<ExchangeItem>,
    pub last: u64,
    /// The owner key of the hub, to look its card up in `personas`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hub: String,
    /// What the entries were picked by: for a hub the keys of the workers whose views can be
    /// opened, then, each after `UNOPENED`, those a worktree holds whose view cannot be; for a
    /// worker its own keys, with `HUB_CLOSED` added when its hub's view cannot be.
    /// Workers come and go and a directory is used again for other work, so a page holding entries
    /// picked otherwise reads again from the start.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub owner: String,
    /// The card of every owner in the log. This and the two maps below are whole on every answer,
    /// so a name or title learned late reaches entries the page already holds.
    pub personas: BTreeMap<String, PersonaCard>,
    /// The card of every persona key recorded in the log.
    pub cards: BTreeMap<String, PersonaCard>,
    /// The titles of the entries' tasks by the worker's owner key, as ids are unique only per hub.
    /// A task that cannot be read has none.
    pub tasks: BTreeMap<String, String>,
}

/// In a worker's `owner` when the entries of its hub's channel are shown to it too. Never a key,
/// which has a `:`.
const HUB_CLOSED: &str = "hub-closed";

/// Before a key in a hub's `owner` that a worktree holds but whose view cannot be opened.
const UNOPENED: &str = "unopened:";

/// Whether the chat view of `owner`'s session can be opened: the page offers it for a session that
/// has a name and whose conversation the board can read (`personaChatCouldOpen` in
/// src/ui/persona-chat-view.js). `readable` is asked only when there is a name.
fn can_open(personas: &Personas, owner: &str, readable: impl FnOnce() -> bool) -> bool {
    personas.of(owner).is_some() && readable()
}

/// Whether `owner` is a task of a board other than `slug`, in any repository: a hub can tell a
/// worker that is not its own.
fn of_another_board(owner: &str, slug: &str) -> bool {
    owner
        .strip_prefix("task:")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(board, _)| board != slug)
}

/// The keys the view of the worker in `worktree` picks its entries by.
fn worker_keys(nwo: &str, worktree: &Path) -> BTreeSet<String> {
    [
        persona_owner_of_worker(nwo, worktree),
        persona_session_owner(worktree),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The keys the repository's worktrees hold, by whether a worker's view that reads the hub's log
/// can be opened. A key in neither is held by none of them.
#[derive(Default)]
struct HeldKeys {
    open: BTreeSet<String>,
    unopened: BTreeSet<String>,
}

/// The keys of the workers, running or not, as the hub `slug` sees them. All of a worker's keys, as its view
/// shows the entries of each, also the one it held before its task.
fn held_worker_keys(
    state: &Path,
    settings: &Settings,
    personas: &Personas,
    nwo: &str,
    main: &str,
    slug: &str,
) -> Result<HeldKeys, String> {
    let mut held = HeldKeys::default();
    for worktree in worktrees_shared(main)? {
        let path = Path::new(&worktree.path);
        // The view of another hub's worker reads that hub's log, so it never shows this one's.
        let openable = slug_for(nwo, worker_hub_key(path).as_deref()) == slug
            && persona_owner_of_worker(nwo, path).is_some_and(|owner| {
                can_open(personas, &owner, || {
                    worker_shows_conversation(state, path, || {
                        default_command(&without_choice(settings), Role::Worker).program()
                    })
                })
            });
        let keys = if openable {
            &mut held.open
        } else {
            &mut held.unopened
        };
        keys.extend(worker_keys(nwo, path));
    }
    held.unopened.retain(|key| !held.open.contains(key));
    Ok(held)
}

/// The exchange of the board of session `id`, keeping only entries after `after`. An entry is in
/// the view of its channel (`exchange_channel`), and in the other one when that view cannot be
/// opened. One exception: what is in a worker's channel by rule leaves with the channel once no
/// worktree holds its key, so that a finished worker's does not fill the hub's view. Empty while
/// persona mode is off.
pub fn session_exchange_of(
    server: &Server,
    id: &str,
    after: u64,
) -> Result<SessionExchange, String> {
    let personas = read_machine_personas(&server.ctx.state);
    if !personas.enabled {
        return Ok(SessionExchange::default());
    }
    let settings = settings_now(server);
    let session = find_session(server, &settings, id)?;
    let nwo = &server.ctx.repo.nwo;
    let worktree = Path::new(&session.worktree);
    // A worker sees the entries of the keys it holds, never of its directory, which others had.
    let (slug, own) = if session.kind == "hub" {
        (slug_for(nwo, session.key.as_deref()), None)
    } else {
        (
            slug_for(nwo, worker_hub_key(worktree).as_deref()),
            Some(worker_keys(nwo, worktree)),
        )
    };
    // Which channel's entries are this view's, and what says so in `owner`.
    let (held, hub_closed) = match &own {
        Some(_) => (
            HeldKeys::default(),
            !can_open(&personas, &persona_hub_owner(&slug), || {
                // As `hub_sessions` shows the hub.
                hub_shows_conversation(&server.ctx.state, &slug, |started| match started {
                    true => default_command(&without_choice(&settings), Role::Hub).program(),
                    false => default_command(&settings, Role::Hub).program(),
                })
            }),
        ),
        None => (
            held_worker_keys(
                &server.ctx.state,
                &settings,
                &personas,
                nwo,
                &server.ctx.repo.main,
                &slug,
            )?,
            false,
        ),
    };
    let read = read_exchange(&server.ctx.state, &slug, 0)?;
    let entries: Vec<ExchangeEntry> = read
        .entries
        .into_iter()
        .filter(|entry| match &own {
            Some(keys) => entry.worker.as_ref().is_some_and(|w| keys.contains(w)),
            None => true,
        })
        .collect();
    let shown = |entry: &ExchangeEntry| {
        use ExchangeChannel::{Hub, Worker, WorkerByDefault};
        let worker = entry.worker.as_ref();
        match (exchange_channel(entry), &own) {
            (Worker | WorkerByDefault, Some(_)) | (Hub, None) => true,
            (Hub, Some(_)) => hub_closed,
            (WorkerByDefault, None) => !worker.is_some_and(|w| held.open.contains(w)),
            (Worker, None) => {
                worker.is_none_or(|w| held.unopened.contains(w) || of_another_board(w, &slug))
            }
        }
    };
    let tasks = task_titles(&server.ctx.state, &entries);
    let mut out = exchange_of(&personas, persona_hub_owner(&slug), entries, after, shown);
    out.tasks = tasks;
    out.last = read.last;
    let mut picked: Vec<String> = own.unwrap_or(held.open).into_iter().collect();
    picked.extend(held.unopened.iter().map(|key| format!("{UNOPENED}{key}")));
    if hub_closed {
        picked.push(HUB_CLOSED.to_string());
    }
    out.owner = picked.join(" ");
    Ok(out)
}

/// The titles of the entries' tasks by their worker's owner key, each read from the board that key
/// names. A record that is not there or cannot be read, or a blank title, is left out.
fn task_titles(state: &Path, entries: &[ExchangeEntry]) -> BTreeMap<String, String> {
    let owners: BTreeSet<&str> = entries
        .iter()
        .filter_map(|entry| entry.worker.as_deref())
        .collect();
    owners
        .into_iter()
        .filter_map(|owner| {
            let (slug, id) = owner.strip_prefix("task:")?.split_once('/')?;
            let title = crate::task::get(state, slug, id).ok()?.title;
            let title = title.trim();
            (!title.is_empty()).then(|| (owner.to_string(), title.to_string()))
        })
        .collect()
}

/// Every entry carries the keys recorded with it, so a bubble keeps its name whoever its owner is
/// given later. An owner's card is its current persona, else the newest one the log recorded, in an
/// entry of the other view too: only the entries handed out are cut to those `shown`.
fn exchange_of(
    personas: &Personas,
    hub: String,
    entries: Vec<ExchangeEntry>,
    after: u64,
    shown: impl Fn(&ExchangeEntry) -> bool,
) -> SessionExchange {
    let card = |key: &str| Some(PersonaCard::of(&personas.of_key(key)?));
    let mut owners: BTreeMap<String, PersonaCard> = BTreeMap::new();
    let mut cards: BTreeMap<String, PersonaCard> = BTreeMap::new();
    let mut note = |owner: &str, recorded: Option<&String>| {
        let held = recorded.and_then(|key| Some((key, card(key)?)));
        if let Some((key, held)) = &held {
            cards.insert((*key).clone(), held.clone());
        }
        if let Some(item) = personas.of(owner) {
            owners.insert(owner.to_string(), PersonaCard::of(item));
        } else if let Some((_, held)) = held {
            owners.insert(owner.to_string(), held);
        }
    };
    note(&hub, None);
    // Oldest first, so that the newest recorded one is the one left.
    for entry in &entries {
        note(&hub, entry.hub_persona.as_ref());
        if let Some(worker) = &entry.worker {
            note(worker, entry.worker_persona.as_ref());
        }
    }
    let entries = entries
        .into_iter()
        .filter(|entry| entry.seq > after && shown(entry))
        .map(|entry| ExchangeItem {
            seq: entry.seq,
            at: entry.at,
            dir: entry.dir,
            event: entry.event,
            kind: entry.kind,
            subject: entry.subject,
            body: entry.body,
            line: entry.line,
            worker: entry.worker,
            task: entry.task,
            worktree: entry.worktree,
            worker_persona: entry.worker_persona,
            hub_persona: entry.hub_persona,
        })
        .collect();
    SessionExchange {
        entries,
        hub,
        personas: owners,
        cards,
        ..SessionExchange::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasks_of_two_boards_sharing_an_id_keep_their_own_titles() {
        let state = tempfile::tempdir().unwrap();
        for (slug, title) in [("one", "First"), ("two", "Second")] {
            let task = crate::task::Task::new(
                "t1".to_string(),
                crate::task::Kind::Start,
                title.to_string(),
                crate::task::DoneWhen::Pr,
                "20261001T000000Z",
            );
            let dir = state.path().join("tasks").join(slug);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("t1.json"), serde_json::to_string(&task).unwrap()).unwrap();
        }
        let entry = |worker: &str| -> ExchangeEntry {
            serde_json::from_value(serde_json::json!({
                "at": 0, "dir": "toHub", "event": "message", "worker": worker,
            }))
            .unwrap()
        };
        let titles = task_titles(
            state.path(),
            &[
                entry("task:one/t1"),
                entry("task:two/t1"),
                entry("task:two/gone"),
            ],
        );
        assert_eq!(
            titles,
            BTreeMap::from([
                ("task:one/t1".to_string(), "First".to_string()),
                ("task:two/t1".to_string(), "Second".to_string()),
            ])
        );
    }

    #[test]
    fn a_card_recorded_in_an_entry_of_the_other_view_still_names_the_worker() {
        let sandbox = crate::testing::Sandbox::empty();
        let state = sandbox.state();
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(state.join("personas.json"), r#"{"enabled": true}"#).unwrap();
        let personas = read_machine_personas(&state);
        let entry = |seq: u64, kind: &str, persona: Option<&str>| -> ExchangeEntry {
            serde_json::from_value(serde_json::json!({
                "seq": seq, "at": 0, "dir": "toHub", "event": "message", "kind": kind,
                "worker": "worker:a", "workerPersona": persona,
            }))
            .unwrap()
        };
        let out = exchange_of(
            &personas,
            "hub:s".to_string(),
            vec![
                entry(1, "report", None),
                entry(2, "answer", Some("builtin:2")),
            ],
            0,
            |entry| exchange_channel(entry) == ExchangeChannel::Hub,
        );
        assert_eq!(out.entries.iter().map(|e| e.seq).collect::<Vec<_>>(), [1]);
        assert!(out.personas.contains_key("worker:a"));
    }
}
