//! What each hub's row says about its hub note: whether one can be asked for, whether one is
//! being waited for, and whether one is waiting to be read.

use serde_json::{Value, json};

use crate::infra::clock::{epoch_from_stamp, now_secs};
use crate::kernel::agents;
use crate::kernel::config::{RoleKey, Settings};
use crate::lifecycle::hub::{
    hub_context_for_agent, hub_note_restart_command, hub_note_settings_refusal, hub_record_agent,
    hub_start_agent,
};
use crate::mail::RepoHub;
use crate::registry::{
    self, Context, ENDED_CANCELLED, ENDED_DONE, ENDED_START_FAILED, HubNotes, ProcessTable,
};

/// How long after a reset on a hub note a hub that is not there yet counts as coming up: the
/// page's `HUB_STARTING_MS`.
const HUB_COMING_UP_SECS: i64 = 15;

/// How long a request that came to nothing is said on its hub.
const FAILURE_SHOWN_SECS: i64 = 24 * 60 * 60;

/// Fill `hubs[].handOver`. Only cheap checks: whether the hub sits in a pane that can be closed
/// is asked when the request is made.
pub(super) fn attach_to_hubs(
    ctx: &Context,
    resident: bool,
    processes: &ProcessTable,
    hubs: &mut [RepoHub],
) {
    // A board a hub serves answers the request 404, as it does a reset.
    let settings_refusal = match resident {
        true => hub_note_settings_refusal(ctx),
        false => Some("only the resident server can reset a hub".to_string()),
    };
    for hub in hubs {
        hub.hand_over = Some(hand_over_of(ctx, processes, hub, &settings_refusal));
    }
}

/// How the last request came to nothing, to be said on the hub for a day: the notification that
/// said it may be turned off.
fn last_failure(ctx: &Context, hub: &RepoHub, notes: &HubNotes) -> Option<Value> {
    let ended = notes.last_ended.as_ref()?;
    let said = notes.request.is_none()
        && !matches!(ended.why.as_str(), ENDED_DONE | ENDED_CANCELLED)
        && epoch_from_stamp(&ended.at).is_some_and(|at| now_secs() - at < FAILURE_SHOWN_SECS);
    // Built here, so that the address is right and quoted: the page only shows it. A parent
    // hub whose key is not known has no command, only the board's start button.
    let command = (ended.why == ENDED_START_FAILED && (!hub.parent || hub.key.is_some()))
        .then(|| ctx.repo.clone().addressed(hub.key.as_deref()).ok())
        .flatten()
        .map(|repo| {
            let agent = ended.start_on().and_then(|start| {
                hub_start_agent(
                    ctx,
                    Some(&start.agent),
                    start.agent_over.as_deref(),
                    start.moving,
                )
            });
            hub_note_restart_command(&repo, agent.as_deref())
        });
    let move_to = ended
        .start_on()
        .filter(|start| start.moving)
        .map(|start| start.agent.as_str());
    said.then(|| json!({ "at": ended.at, "why": ended.why, "command": command, "agent": move_to }))
}

fn hand_over_of(
    ctx: &Context,
    processes: &ProcessTable,
    hub: &RepoHub,
    settings_refusal: &Option<String>,
) -> Value {
    let notes = registry::hub_notes(&ctx.state, &hub.slug);
    let (request, note) = match &notes {
        Ok(notes) => (notes.request.as_ref(), notes.note.as_ref()),
        Err(_) => (None, None),
    };
    let why = if let Err(why) = &notes {
        Some(why.clone())
    } else if request.is_some() {
        Some("a hub note was already asked for".to_string())
    } else if let Some(why) = settings_refusal {
        Some(why.clone())
    } else if let Some(why) = reset_agent_refusal(ctx, hub) {
        Some(why)
    } else if !hub.state.present {
        Some("the hub is not running".to_string())
    } else if hub.parent && hub.key.is_none() {
        Some("the key of this hub is not known".to_string())
    } else if registry::hub_agent_session(&ctx.state, processes, &hub.slug).is_none() {
        Some(
            "the hub has no agent session in the ledger, so its turn cannot be followed"
                .to_string(),
        )
    } else {
        None
    };
    let record = match registry::read_hub_record(&ctx.state, &hub.slug) {
        registry::Recorded::Found(record) => Ok(Some(record)),
        registry::Recorded::Absent => Ok(None),
        registry::Recorded::Unreadable => Err(registry::hub_cannot_tell(&ctx.state, &hub.slug)),
    };
    let current = match record.as_ref() {
        Ok(Some(record)) => hub_record_agent(record).map(str::to_string),
        _ => registry::hub_session(&ctx.state, &hub.slug).and_then(|saved| {
            saved
                .agent_name()
                .or_else(|| saved.agent())
                .map(str::to_string)
        }),
    };
    let agents = move_targets(&ctx.settings, current.as_deref());
    // Not the configured role's refusal: a move names another. Unreadable notes stop only the
    // move that waits for one.
    let move_why = if request.is_some() {
        Some("a hub note was already asked for".to_string())
    } else if let Some(why) = settings_refusal {
        Some(why.clone())
    } else if hub.parent && hub.key.is_none() {
        Some("the key of this hub is not known".to_string())
    } else if let Err(why) = &record {
        Some(why.clone())
    } else if let Some(why) = &ctx.settings.roles.unreadable {
        Some(why.clone())
    } else if agents.is_empty() {
        Some("no other agent can be a hub".to_string())
    } else {
        None
    };
    let followable = hub.state.present
        && registry::hub_agent_session(&ctx.state, processes, &hub.slug).is_some();
    json!({
        "currentAgent": current,
        "agents": agents,
        "canMove": move_why.is_none(),
        "canSaveAndMove": move_why.is_none() && followable && notes.is_ok(),
        "moveWhy": move_why,
        "nextAgent": request.filter(|r| r.moving).and_then(|r| r.agent.as_deref()),
        "canRequest": why.is_none(),
        "why": why,
        "pending": request.is_some(),
        "requestedAt": request.map(|r| r.requested_at.as_str()),
        "written": request.is_some_and(|r| r.written_at.is_some()),
        // Between the stop and the start: the hub is not down, it is turning over.
        "stopping": request.is_some_and(|r| r.stopping_at.is_some()),
        "wakeNote": request.and_then(|r| r.wake_note.as_deref()),
        // The new hub's window is open and it has not registered yet: no start is to be offered.
        "starting": !hub.state.present
            && notes.as_ref().is_ok_and(|notes| {
                notes.last_ended.as_ref().is_some_and(|ended| {
                    ended.why == ENDED_DONE
                        && epoch_from_stamp(&ended.at)
                            .is_some_and(|at| now_secs() - at < HUB_COMING_UP_SECS)
                })
            }),
        "lastFailure": notes.as_ref().ok().and_then(|notes| last_failure(ctx, hub, notes)),
        "unread": note.map(|n| json!({
            "writtenAt": n.written_at,
            "stopped": n.stopped_at.is_some(),
        })),
    })
}

/// The agents a hub could be moved to: those that can be a hub, without the one it is on.
pub(super) fn move_targets(settings: &Settings, current: Option<&str>) -> Vec<String> {
    settings
        .agents
        .keys()
        .filter(|name| Some(name.as_str()) != current)
        .filter(|name| agents::role_agent_refusal(settings, RoleKey::Hub, name).is_none())
        .cloned()
        .collect()
}

/// Why the agent a reset of `hub` would start it on cannot: the one kept with it, or else the
/// configured one.
fn reset_agent_refusal(ctx: &Context, hub: &RepoHub) -> Option<String> {
    let kept = match registry::read_hub_record(&ctx.state, &hub.slug) {
        registry::Recorded::Found(record) => {
            agents::kept_hub_agent(&ctx.settings, record.one_off_agent(), record.one_off_over())
        }
        _ => None,
    };
    match hub_context_for_agent(ctx, kept.as_deref()) {
        Ok(start) => agents::role_refusal(&start.settings, RoleKey::Hub).err(),
        Err(why) => Some(why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mail::RepoHubState;

    fn hub(present: bool) -> RepoHub {
        RepoHub {
            id: "hub".to_string(),
            parent: false,
            key: None,
            name: "adjutant-acme-widget".to_string(),
            title: None,
            title_state: None,
            slug: "acme-widget".to_string(),
            state: RepoHubState {
                present,
                stale: false,
                pid: None,
                started_at: None,
            },
            inbox_count: 0,
            unseen: 0,
            seen: 0,
            requests_unseen: 0,
            oldest_unseen_at: None,
            inbox: Vec::new(),
            children: 0,
            persona: None,
            hand_over: None,
        }
    }

    #[test]
    fn a_hubs_row_says_why_no_note_can_be_asked_for_and_what_is_waiting() {
        let sandbox =
            crate::testing::Sandbox::new(r#"{"repos": {}, "terminal": {"preset": "tmux"}}"#);
        let repo = crate::kernel::identity::RepoInfo {
            main: "/tmp/acme-widget".to_string(),
            nwo: "acme/widget".to_string(),
            repo: "widget".to_string(),
            hub: None,
            slug: "acme-widget".to_string(),
            hub_name: "adjutant-acme-widget".to_string(),
            nwo_source: "dirname",
        };
        let ctx = registry::context_at(repo, sandbox.state()).unwrap();
        let of_board = |resident, present| {
            let mut hubs = [hub(present)];
            attach_to_hubs(&ctx, resident, &ProcessTable::each(), &mut hubs);
            hubs[0].hand_over.take().unwrap()
        };
        let of = |present| of_board(true, present);
        // A stopped hub can be moved, not asked: and a board a hub serves does neither.
        let stopped = of(false);
        assert_eq!(stopped["canMove"], true);
        assert_eq!(stopped["canSaveAndMove"], false);
        assert_eq!(stopped["moveWhy"], Value::Null);
        assert_eq!(stopped["currentAgent"], Value::Null);
        assert!(
            stopped["agents"]
                .as_array()
                .unwrap()
                .contains(&json!("codex"))
        );
        assert_eq!(of_board(false, true)["canMove"], false);
        let alone = of_board(false, true);
        assert_eq!(alone["canRequest"], false);
        assert!(alone["why"].as_str().unwrap().contains("resident"));
        let down = of(false);
        assert_eq!(down["canRequest"], false);
        assert_eq!(down["why"], "the hub is not running");
        assert!(of(true)["why"].as_str().unwrap().contains("ledger"));

        // Notes that cannot be read stop the move that waits for one, and no other.
        let notes = ctx.state.join("hub-notes/acme-widget.json");
        std::fs::create_dir_all(notes.parent().unwrap()).unwrap();
        std::fs::write(&notes, "{ not json").unwrap();
        let unreadable = of(true);
        assert_eq!(unreadable["canMove"], true, "{unreadable}");
        assert_eq!(unreadable["canSaveAndMove"], false);
        assert_eq!(unreadable["moveWhy"], Value::Null);
        std::fs::remove_file(&notes).unwrap();

        registry::begin_hub_note_request(
            &ctx.state,
            "acme-widget",
            registry::NoteRequest {
                id: "r1".to_string(),
                requested_at: "20260101T000000Z".to_string(),
                session_id: "s1".to_string(),
                ..registry::NoteRequest::default()
            },
        )
        .unwrap();
        registry::note_hub_note_wake(&ctx.state, "acme-widget", "r1", Some("busy")).unwrap();
        let pending = of(true);
        assert_eq!(pending["pending"], true);
        assert_eq!(pending["canMove"], false);
        assert_eq!(pending["nextAgent"], Value::Null);
        assert_eq!(pending["written"], false);
        assert_eq!(pending["stopping"], false);
        assert_eq!(pending["wakeNote"], "busy");
        assert_eq!(pending["unread"], Value::Null);
        assert_eq!(pending["starting"], false);

        // Ended `done` a moment ago and not registered yet: coming up. Not once it is there,
        // and not for a request that ended another way.
        registry::end_hub_note_request(&ctx.state, "acme-widget", "r1", ENDED_DONE, false).unwrap();
        assert_eq!(of(false)["starting"], true);
        assert_eq!(of(true)["starting"], false);
        let path = ctx.state.join("hub-notes/acme-widget.json");
        let done = std::fs::read_to_string(&path).unwrap();
        let old = |at: &str| {
            let mut value: Value = serde_json::from_str(&done).unwrap();
            value["lastEnded"]["at"] = json!(at);
            std::fs::write(&path, value.to_string()).unwrap();
        };
        old(&crate::infra::clock::utc_stamp(
            now_secs() - HUB_COMING_UP_SECS,
        ));
        assert_eq!(of(false)["starting"], false);
        std::fs::write(&path, done.replace("\"done\"", "\"cancelled\"")).unwrap();
        assert_eq!(of(false)["starting"], false);
        assert_eq!(of(false)["lastFailure"], Value::Null);

        // What came to nothing is said for a day, and not once another request is made.
        let failed = done.replace("\"done\"", "\"not-written\"");
        std::fs::write(&path, &failed).unwrap();
        assert_eq!(of(true)["lastFailure"]["why"], "not-written");
        assert_eq!(of(true)["lastFailure"]["command"], Value::Null);
        // The command for a start that failed names the hub and the repository, quoted.
        std::fs::write(&path, done.replace("\"done\"", "\"start-failed\"")).unwrap();
        let parent = |key: Option<&str>| {
            let mut row = hub(false);
            row.parent = true;
            row.key = key.map(str::to_string);
            let mut hubs = [row];
            attach_to_hubs(&ctx, true, &ProcessTable::each(), &mut hubs);
            hubs[0].hand_over.take().unwrap()["lastFailure"]["command"].clone()
        };
        assert_eq!(
            of(false)["lastFailure"]["command"],
            "adj hub --new --repo acme/widget"
        );
        assert_eq!(
            parent(Some("#123")),
            "adj hub --new --repo acme/widget --hub='#123'"
        );
        assert_eq!(parent(None), Value::Null);
        std::fs::write(&path, done.clone()).unwrap();
        assert_eq!(of(true)["lastFailure"], Value::Null);
        std::fs::write(&path, &failed).unwrap();
        old(&crate::infra::clock::utc_stamp(
            now_secs() - FAILURE_SHOWN_SECS,
        ));
        assert_eq!(of(true)["lastFailure"], Value::Null);
        std::fs::write(&path, &failed).unwrap();
        registry::begin_hub_note_request(
            &ctx.state,
            "acme-widget",
            registry::NoteRequest {
                id: "r2".to_string(),
                ..registry::NoteRequest::default()
            },
        )
        .unwrap();
        assert_eq!(of(true)["lastFailure"], Value::Null);
    }
}
