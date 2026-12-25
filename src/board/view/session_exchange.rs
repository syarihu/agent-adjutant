//! What passed between a hub and its workers, for one session's chat view.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Serialize;

use crate::board::{Server, settings_now};
use crate::kernel::identity::slug_for;
use crate::mail::{ExchangeDir, ExchangeEntry, ExchangeEvent, read_exchange};
use crate::registry::{
    Personas, persona_hub_owner, persona_owner_of_worker, persona_session_owner,
    read_machine_personas, worker_hub_key,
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
    /// For a worker session, the keys its entries were picked by. A directory is used again for
    /// other work, so a page holding entries for other keys reads again from the start.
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

/// The exchange of the board of session `id`, keeping only entries after `after`: all of it for a
/// hub, its own side for a worker. Empty while persona mode is off.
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
        let keys: BTreeSet<String> = [
            persona_owner_of_worker(nwo, worktree),
            persona_session_owner(worktree),
        ]
        .into_iter()
        .flatten()
        .collect();
        (
            slug_for(nwo, worker_hub_key(worktree).as_deref()),
            Some(keys),
        )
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
    let tasks = task_titles(&server.ctx.state, &entries);
    let mut out = exchange_of(&personas, persona_hub_owner(&slug), entries, after);
    out.tasks = tasks;
    out.last = read.last;
    out.owner = own
        .map(|keys| keys.into_iter().collect::<Vec<_>>().join(" "))
        .unwrap_or_default();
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
/// given later. An owner's card is its current persona, else the newest one the log recorded.
fn exchange_of(
    personas: &Personas,
    hub: String,
    entries: Vec<ExchangeEntry>,
    after: u64,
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
        .filter(|entry| entry.seq > after)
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
}
