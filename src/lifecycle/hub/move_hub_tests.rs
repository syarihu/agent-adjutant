//! Moving a hub to another agent, and the agent kept with it, with the machine handed in.

use std::cell::Cell;

use super::await_moved_hub::await_moved_hub_with;
use super::follow_hub_note::{Following, follow_hub_note_with, preflight_refusal};
use super::move_hub::{HubMoveAs, MovingHub, move_hub_with};
use super::request_hub_note::{Asking, request_hub_note_with};
use super::start::start_hub_with;
use super::{
    AutoResume, HubMoved, HubNoteStep, HubNoteWithdrawn, HubRequest, HubStart, Planned, Skip,
    TabOutcome, hub_note_restart_command, kept_agent_of_hub, plan_launch,
};
use crate::infra::clock::{epoch_from_stamp, now_secs};
use crate::infra::terminal::Performed;
use crate::registry::{
    self, AgentSession, AgentStatus, Context, HubNoteInput, HubNotes, Liveness, StartedOn,
};

const SLUG: &str = "acme-widget";

struct Fixture {
    _sandbox: crate::testing::Sandbox,
    _main: tempfile::TempDir,
    ctx: Context,
}

const CONFIG: &str = r#"{"repos": {}, "terminal": {"preset": "tmux"},
    "agents": {"worker-only": {"runner": "x {prompt}"},
               "elsewhere": {"runner": "e {prompt}", "hubRunner": "acme-missing {prompt}"}}}"#;

/// A started-on record for a hub on `agent`, named for it alone when `one_off`.
fn on(agent: &str, one_off: bool) -> StartedOn {
    let mut started = StartedOn::from_runner(&format!("{agent} {{prompt}}")).named(Some(agent));
    if one_off {
        started.one_off_agent = Some(agent.to_string());
    }
    started
}

impl Fixture {
    fn new() -> Fixture {
        Fixture::with(CONFIG)
    }

    fn with(config: &str) -> Fixture {
        let sandbox = crate::testing::Sandbox::new(config);
        let main = tempfile::tempdir().unwrap();
        let repo = crate::kernel::identity::RepoInfo {
            main: main.path().to_string_lossy().to_string(),
            nwo: "acme/widget".to_string(),
            repo: "widget".to_string(),
            hub: None,
            slug: SLUG.to_string(),
            hub_name: "adjutant-acme-widget".to_string(),
            nwo_source: "dirname",
        };
        let ctx = registry::context_at(repo, sandbox.state()).unwrap();
        Fixture {
            _sandbox: sandbox,
            _main: main,
            ctx,
        }
    }

    /// A running hub (this process) started as `started`, with its session saved.
    fn running(started: &StartedOn) -> Fixture {
        let f = Fixture::new();
        f.claim(started);
        f.save(started);
        f
    }

    fn claim(&self, started: &StartedOn) {
        registry::claim_hub(
            &self.ctx.state,
            SLUG,
            &self.ctx.repo.hub_name,
            &self.ctx.repo.main,
            false,
            None,
            None,
            Some(started),
        )
        .unwrap();
    }

    fn save(&self, started: &StartedOn) {
        registry::save_hub_session(
            &self.ctx.state,
            SLUG,
            &self.ctx.repo.nwo,
            None,
            &self.ctx.repo.hub_name,
            "sid-saved",
            Some(started),
        )
        .unwrap();
    }

    fn forget_record(&self) {
        std::fs::remove_file(self.ctx.state.join("hubs/acme-widget.json")).unwrap();
    }

    fn notes(&self) -> HubNotes {
        registry::hub_notes(&self.ctx.state, SLUG).unwrap()
    }

    fn untouched(&self) -> bool {
        !self.ctx.state.join("hub-notes/acme-widget.json").exists()
            && registry::read_hub_record(&self.ctx.state, SLUG) != registry::Recorded::Absent
            && crate::mail::pending(&self.ctx.state, SLUG)
                .messages
                .is_empty()
    }

    fn ask(&self, move_to: Option<&str>) -> Result<(), String> {
        request_hub_note_with(
            &self.ctx,
            move_to,
            &Asking {
                stoppable: &|_| Ok(()),
                row: &|| Some(row(AgentStatus::Done, now_secs() - 100)),
                liveness: &|_, _| Liveness::Alive,
                wake: &|_| None,
                on_path: &|program| program != "acme-missing",
            },
        )
        .map(|_| ())
    }

    /// Ask for a move, write the note and let a pass see the turn end; gives back when.
    fn written_and_ended(&self, move_to: Option<&str>) -> i64 {
        self.ask(move_to).unwrap();
        let id = self.notes().request.unwrap().id;
        registry::write_hub_note(
            &self.ctx.state,
            SLUG,
            HubNoteInput {
                next: Some("merge".to_string()),
                ..HubNoteInput::default()
            },
            Some("s1"),
            Some(&id),
        )
        .unwrap();
        let ended = epoch_from_stamp(&self.notes().note.unwrap().written_at).unwrap();
        assert_eq!(Pass::at(ended, ended).run(self).0, None);
        ended
    }
}

fn row(status: AgentStatus, updated_at: i64) -> AgentSession {
    AgentSession {
        session_id: "s1".to_string(),
        status: Some(status),
        updated_at: Some(updated_at),
        ..AgentSession::default()
    }
}

fn opened() -> TabOutcome {
    TabOutcome::Opened(Performed {
        description: "started".to_string(),
        script: String::new(),
        ran: true,
        screen: false,
        seen: None,
    })
}

/// One pass of the job.
struct Pass<'a> {
    now: i64,
    ended: i64,
    old_hub: Liveness,
    /// Run as the start: says what it came to.
    start: Option<&'a dyn Fn() -> TabOutcome>,
    /// What the hub that registered in an opened window turns out to be.
    registered: Option<bool>,
}

impl<'a> Pass<'a> {
    fn at(now: i64, ended: i64) -> Pass<'a> {
        Pass {
            now,
            ended,
            old_hub: Liveness::Alive,
            start: None,
            registered: None,
        }
    }

    /// The step, and the agent each start was given.
    fn run(&self, f: &Fixture) -> (Option<HubNoteStep>, Vec<Option<String>>) {
        let starts = std::cell::RefCell::new(Vec::new());
        let step = follow_hub_note_with(
            &f.ctx,
            &Following {
                now: self.now,
                row: &|| Some(row(AgentStatus::Done, self.ended)),
                liveness: &|_, _| self.old_hub,
                wake: &|_| None,
                guard: &|| Ok(Box::new(|_| {})),
                preflight: &|_| Ok(()),
                stop: &|_, _| Ok(Some(true)),
                start: &|agent| {
                    starts.borrow_mut().push(agent.map(str::to_string));
                    Ok(match self.start {
                        Some(start) => start(),
                        None => opened(),
                    })
                },
                registered: &|_| self.registered,
            },
        );
        (step.map(|pass| pass.step), starts.into_inner())
    }
}

// ── asking ───────────────────────────────────────────────────────

#[test]
fn a_move_that_cannot_be_made_is_refused_before_anything_is_written() {
    let f = Fixture::running(&on("claude", false));
    for (agent, why) in [
        ("nobody", "not an agent"),
        ("worker-only", "cannot be a hub"),
        ("elsewhere", "was not found on PATH"),
        ("claude", "on claude already"),
    ] {
        let err = f.ask(Some(agent)).unwrap_err();
        assert!(err.contains(why), "{agent}: {err}");
        assert!(f.untouched(), "{agent}");
    }
}

#[test]
fn a_move_is_recorded_on_the_request_and_said_in_the_message() {
    let f = Fixture::running(&on("claude", false));
    f.ask(Some("codex")).unwrap();
    let request = f.notes().request.unwrap();
    assert_eq!(request.agent.as_deref(), Some("codex"));
    assert!(request.moving);
    let messages = crate::mail::pending(&f.ctx.state, SLUG).messages;
    let body = crate::mail::read(&f.ctx.state, SLUG, &messages[0].name).unwrap();
    for part in ["moved to the agent codex", "not a tool name or an id"] {
        assert!(body.contains(part), "{part}: {body}");
    }
}

// ── from the note to the new hub ─────────────────────────────────

#[test]
fn a_hub_that_wrote_its_note_is_started_on_the_agent_asked_for() {
    let f = Fixture::running(&on("claude", false));
    let ended = f.written_and_ended(Some("codex"));
    let (step, starts) = Pass::at(ended + 10, ended).run(&f);
    assert_eq!(step, Some(HubNoteStep::Reset));
    assert_eq!(starts, [Some("codex".to_string())]);
    let last = f.notes().last_ended.unwrap();
    assert_eq!(last.why, registry::ENDED_DONE);
    assert_eq!(last.start_on().unwrap().agent, "codex");
}

#[test]
fn a_reset_keeps_the_agent_named_for_the_hub_and_no_other() {
    for (started, agent) in [
        (on("codex", true), Some("codex")),
        (on("claude", false), None),
    ] {
        let f = Fixture::running(&started);
        f.ask(None).unwrap();
        let request = f.notes().request.unwrap();
        assert_eq!(request.agent.as_deref(), agent);
        assert!(!request.moving);
        let body = {
            let messages = crate::mail::pending(&f.ctx.state, SLUG).messages;
            crate::mail::read(&f.ctx.state, SLUG, &messages[0].name).unwrap()
        };
        assert!(body.contains("pressed reset"), "{body}");
    }
    // A reset that finds a hub up is done whatever that one is on.
    let f = Fixture::running(&on("codex", true));
    let ended = f.written_and_ended(None);
    let taken = || {
        f.claim(&on("claude", false));
        TabOutcome::AlreadyRunning(registry::hub_status(
            &f.ctx.state,
            SLUG,
            &f.ctx.repo.hub_name,
        ))
    };
    let pass = Pass {
        start: Some(&taken),
        ..Pass::at(ended + 10, ended)
    };
    let (step, starts) = pass.run(&f);
    assert_eq!(step, Some(HubNoteStep::Reset));
    assert_eq!(starts, [Some("codex".to_string())]);
}

#[test]
fn a_move_that_finds_a_hub_up_on_another_agent_is_not_done() {
    for (found, expected, why) in [
        (
            "claude",
            HubNoteStep::OtherAgent,
            registry::ENDED_OTHER_AGENT,
        ),
        ("codex", HubNoteStep::Reset, registry::ENDED_DONE),
    ] {
        let f = Fixture::running(&on("claude", false));
        let ended = f.written_and_ended(Some("codex"));
        let taken = || {
            f.forget_record();
            f.claim(&on(found, false));
            TabOutcome::AlreadyRunning(registry::hub_status(
                &f.ctx.state,
                SLUG,
                &f.ctx.repo.hub_name,
            ))
        };
        let pass = Pass {
            start: Some(&taken),
            ..Pass::at(ended + 10, ended)
        };
        assert_eq!(pass.run(&f).0, Some(expected), "{found}");
        assert_eq!(f.notes().last_ended.unwrap().why, why, "{found}");
    }
}

#[test]
fn a_move_past_its_deadline_or_with_its_hub_gone_starts_nothing() {
    for (later, old_hub, why) in [
        (
            registry::HUB_NOTE_WAIT_SECS + 1,
            Liveness::Alive,
            HubNoteWithdrawn::NotStopped,
        ),
        (10, Liveness::Gone, HubNoteWithdrawn::HubGone),
    ] {
        let f = Fixture::running(&on("claude", false));
        let ended = f.written_and_ended(Some("codex"));
        let pass = Pass {
            old_hub,
            ..Pass::at(ended + later, ended)
        };
        let (step, starts) = pass.run(&f);
        assert_eq!(step, Some(HubNoteStep::Withdrawn(why)));
        assert!(starts.is_empty());
    }
}

#[test]
fn a_resident_restarted_between_the_stop_and_the_start_of_a_move_pays_it_on_the_agent() {
    let claimed = || {
        let f = Fixture::running(&on("claude", false));
        f.written_and_ended(Some("codex"));
        let request = f.notes().request.unwrap();
        registry::claim_hub_note_stop(
            &f.ctx.state,
            SLUG,
            &request.id,
            "s1",
            &request.written_at.unwrap(),
            None,
        )
        .unwrap();
        f
    };
    let now = now_secs();
    let gone = Pass {
        old_hub: Liveness::Gone,
        ..Pass::at(now + 30, now)
    };
    let f = claimed();
    f.forget_record();
    let (step, starts) = gone.run(&f);
    assert_eq!(step, Some(HubNoteStep::Reset));
    assert_eq!(starts, [Some("codex".to_string())]);

    // A hub another start put there, on another agent: nothing more is started.
    // The sandbox is one at a time.
    drop(f);
    let f = claimed();
    f.forget_record();
    f.claim(&on("claude", false));
    // The record has to name another process than the one asked.
    let path = f.ctx.state.join("hubs/acme-widget.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut record: serde_json::Value = serde_json::from_str(&text).unwrap();
    record["psStarted"] = serde_json::json!("another time");
    std::fs::write(&path, record.to_string()).unwrap();
    let (step, starts) = gone.run(&f);
    assert_eq!(step, Some(HubNoteStep::OtherAgent));
    assert!(starts.is_empty());
}

// ── without a note ───────────────────────────────────────────────

/// `move_hub` with the hub's process alive until it is stopped.
fn moved(f: &Fixture, agent: &str, known: HubMoveAs) -> (Result<HubMoved, String>, usize) {
    let stops = Cell::new(0);
    let result = move_hub_with(
        &f.ctx,
        agent,
        known,
        &MovingHub {
            on_path: &|program| program != "acme-missing",
            liveness: &|_, _| match stops.get() {
                0 => Liveness::Alive,
                _ => Liveness::Gone,
            },
            stoppable: &|_| Ok(()),
            stop: &|_, _| {
                stops.set(stops.get() + 1);
                Ok(Some(true))
            },
        },
    );
    (result, stops.get())
}

#[test]
fn a_move_without_a_note_stops_the_hub_and_leaves_one_in_its_place() {
    let f = Fixture::running(&on("claude", false));
    f.ask(Some("codex")).unwrap();
    let (result, stops) = moved(&f, "codex", HubMoveAs::Running);
    assert_eq!(
        result.unwrap(),
        HubMoved {
            was_running: true,
            warning: None
        }
    );
    assert_eq!(stops, 1);
    let notes = f.notes();
    assert!(notes.request.is_none(), "the pending one is withdrawn");
    let note = notes.note.unwrap();
    assert!(note.unwritten && note.stopped_at.is_some());
    assert_eq!(note.moved_from.as_deref(), Some("claude"));
    assert_eq!(note.saved_session_id.as_deref(), Some("sid-saved"));
}

#[test]
fn a_move_without_a_note_refuses_before_anything_is_stopped() {
    let f = Fixture::running(&on("claude", false));
    use HubMoveAs::{BeforeStart, Running, SeenStopped};
    for (agent, known, why) in [
        ("worker-only", Running, "cannot be a hub"),
        ("elsewhere", Running, "was not found"),
        ("claude", Running, "on claude already"),
        ("codex", BeforeStart, "running at this address"),
        // Shown stopped, started since.
        ("codex", SeenStopped, "running at this address"),
    ] {
        let (result, stops) = moved(&f, agent, known);
        let err = result.unwrap_err();
        assert!(err.contains(why), "{agent}: {err}");
        assert_eq!(stops, 0);
        assert!(f.untouched(), "{agent}");
    }
    // A record that cannot be read is no hub that is gone.
    std::fs::write(f.ctx.state.join("hubs/acme-widget.json"), "{").unwrap();
    assert!(moved(&f, "codex", HubMoveAs::Running).0.is_err());
}

#[test]
fn a_stopped_hub_leaves_a_note_only_for_a_conversation_on_another_agent() {
    for (saved, noted) in [
        (Some("claude"), true),
        (Some("codex"), false),
        (None, false),
    ] {
        let f = Fixture::new();
        if let Some(agent) = saved {
            f.save(&on(agent, false));
        }
        let (result, stops) = moved(&f, "codex", HubMoveAs::Running);
        assert!(!result.unwrap().was_running);
        assert_eq!(stops, 0);
        assert_eq!(f.notes().note.is_some(), noted, "{saved:?}");
    }
}

/// A was stopped on its note, B ran after it without reading it and left none.
#[test]
fn a_note_of_an_earlier_conversation_is_not_the_hand_over_of_the_last_one() {
    let f = Fixture::running(&on("claude", false));
    f.written_and_ended(Some("codex"));
    let request = f.notes().request.unwrap();
    let written = request.written_at.unwrap();
    let state = &f.ctx.state;
    registry::claim_hub_note_stop(state, SLUG, &request.id, "s1", &written, Some("sid-a")).unwrap();
    registry::end_hub_note_request(state, SLUG, &request.id, registry::ENDED_DONE, true).unwrap();
    f.forget_record();
    let (result, _) = moved(&f, "codex", HubMoveAs::SeenStopped);
    assert_eq!(result.unwrap().warning, None);
    let note = f.notes().note.unwrap();
    assert!(note.unwritten);
    assert_eq!(note.saved_session_id.as_deref(), Some("sid-saved"));
    assert_eq!(note.earlier[0].saved_session_id.as_deref(), Some("sid-a"));
}

/// Another clone took the board over since: a second request that is refused does not take it back.
#[test]
fn a_second_request_is_refused_before_the_address_book_is_written() {
    let f = Fixture::running(&on("claude", false));
    f.ask(Some("codex")).unwrap();
    let board = f.ctx.state.join("boards/acme-widget.json");
    std::fs::write(&board, "another clone's").unwrap();
    assert!(f.ask(Some("codex")).unwrap_err().contains("already asked"));
    assert_eq!(std::fs::read_to_string(&board).unwrap(), "another clone's");
}

#[test]
fn a_start_of_a_stopped_hub_leaves_a_claimed_request_alone() {
    let f = Fixture::running(&on("claude", false));
    f.written_and_ended(Some("codex"));
    let request = f.notes().request.unwrap();
    registry::claim_hub_note_stop(
        &f.ctx.state,
        SLUG,
        &request.id,
        "s1",
        &request.written_at.unwrap(),
        Some("sid-saved"),
    )
    .unwrap();
    f.forget_record();
    let before = f.notes();
    let result = move_hub_with(
        &f.ctx,
        "codex",
        HubMoveAs::BeforeStart,
        &MovingHub {
            on_path: &|_| true,
            liveness: &|_, _| Liveness::Gone,
            stoppable: &|_| Ok(()),
            stop: &|_, _| panic!("nothing to stop"),
        },
    );
    assert!(!result.unwrap().was_running);
    assert_eq!(f.notes(), before);
}

#[test]
fn a_stopped_hubs_conversation_with_no_agent_name_is_compared_by_program() {
    let f = Fixture::new();
    f.save(&StartedOn::from_runner("claude {prompt}"));
    assert!(moved(&f, "claude", HubMoveAs::Running).0.is_ok());
    assert!(f.notes().note.is_none());
}

#[test]
fn a_hub_that_left_its_address_and_still_runs_is_not_moved() {
    let f = Fixture::running(&on("claude", false));
    f.ask(Some("codex")).unwrap();
    f.forget_record();
    let (result, stops) = moved(&f, "codex", HubMoveAs::Running);
    assert!(result.unwrap_err().contains("left its address"));
    assert_eq!(stops, 0);
    assert!(f.notes().request.is_some());
}

#[test]
fn the_code_review_hub_is_moved_without_a_note() {
    let f = Fixture::new();
    let review = registry::review_context(&f.ctx.state).unwrap();
    let result = move_hub_with(
        &review,
        "codex",
        HubMoveAs::Running,
        &MovingHub {
            on_path: &|_| true,
            liveness: &|_, _| Liveness::Gone,
            stoppable: &|_| Ok(()),
            stop: &|_, _| Ok(Some(true)),
        },
    );
    assert!(result.unwrap().warning.is_none());
    assert!(
        registry::hub_notes(&review.state, &review.repo.slug)
            .unwrap()
            .note
            .is_none()
    );
}

// ── what a start is on ───────────────────────────────────────────

fn plan(f: &Fixture, agent: Option<&str>, start: HubStart) -> super::Launch {
    let ctx = super::hub_context_for_agent(&f.ctx, agent).unwrap();
    let request = HubRequest {
        start,
        dashboard: None,
        extra: Vec::new(),
    };
    match plan_launch(&ctx, &request).unwrap() {
        Planned::Launch(launch) => launch,
        Planned::Running(_) => panic!("no hub is running"),
    }
}

#[test]
fn an_agent_named_for_a_start_is_recorded_with_what_it_replaced() {
    let f = Fixture::with(r#"{"repos": {}, "roles": {"hub": "claude"}}"#);
    let launch = plan(&f, Some("codex"), HubStart::New);
    assert_eq!(launch.started_on.one_off_agent.as_deref(), Some("codex"));
    assert_eq!(launch.started_on.one_off_over.as_deref(), Some("claude"));
    let plain = plan(&f, None, HubStart::New);
    assert_eq!(plain.started_on.one_off_agent, None);
    assert_eq!(plain.started_on.one_off_over, None);
}

#[test]
fn a_saved_conversation_on_a_named_agent_is_resumed_only_while_it_is_kept() {
    let kept = |roles: &str, over: Option<&str>, agent: Option<&str>| {
        let config = format!(r#"{{"repos": {{}}{roles}}}"#);
        let f = Fixture::with(&config);
        let mut started = on("claude", true);
        started.one_off_over = over.map(str::to_string);
        f.save(&started);
        registry::touch_hub_session(&f.ctx.state, SLUG, "sid-saved").unwrap();
        plan(&f, agent, HubStart::Auto).auto
    };
    let resumed = |auto| matches!(auto, Some(AutoResume::Resuming { .. }));
    let other = |auto| matches!(auto, Some(AutoResume::Skipped(Skip::OtherAgent { .. })));
    // Only claude of the built-in agents can reopen a hub's conversation.
    let chosen = r#", "roles": {"hub": "codex"}"#;
    assert!(resumed(kept(chosen, Some("codex"), None)));
    assert!(resumed(kept("", None, None)));
    // The choice changed, to another.
    assert!(other(kept(chosen, None, None)));
    // Or to none, which starts the agent the conversation is on anyway.
    assert!(resumed(kept("", Some("codex"), None)));
    // Another agent named now.
    assert!(other(kept("", None, Some("codex"))));
}

#[test]
fn a_tab_is_given_the_agent_named_and_never_asks_a_running_hub_to_move() {
    let line = |f: &Fixture, agent: Option<&str>, start| {
        let ctx = super::hub_context_for_agent(&f.ctx, agent).unwrap();
        let TabOutcome::Opened(done) = start_hub_with(&ctx, start, true).unwrap() else {
            panic!("no hub is running");
        };
        done.script
    };
    let f = Fixture::new();
    for start in [HubStart::New, HubStart::Auto] {
        let script = line(&f, Some("codex"), start);
        assert!(script.contains("--agent=codex"), "{script}");
        assert!(script.contains("--new"), "{script}");
    }
    let plain = line(&f, None, HubStart::New);
    assert!(!plain.contains("--agent"), "{plain}");
    // A conversation to come back to is reopened by name, without the agent.
    f.save(&on("claude", false));
    registry::touch_hub_session(&f.ctx.state, SLUG, "sid-saved").unwrap();
    let script = line(&f, Some("claude"), HubStart::Auto);
    assert!(script.contains("--resume"), "{script}");
    assert!(!script.contains("--agent"), "{script}");
}

#[test]
fn the_kept_agent_is_the_records_or_the_saved_sessions_and_never_guessed() {
    let f = Fixture::new();
    assert_eq!(kept_agent_of_hub(&f.ctx), Ok(None));
    f.save(&on("codex", true));
    assert_eq!(kept_agent_of_hub(&f.ctx), Ok(Some("codex".to_string())));
    // The record is what says once there is one.
    f.claim(&on("claude", false));
    assert_eq!(kept_agent_of_hub(&f.ctx), Ok(None));
    std::fs::write(f.ctx.state.join("hubs/acme-widget.json"), "{").unwrap();
    assert!(kept_agent_of_hub(&f.ctx).is_err());
}

#[test]
fn a_printed_restart_names_the_agent_it_is_for() {
    let f = Fixture::new();
    assert_eq!(
        hub_note_restart_command(&f.ctx.repo, Some("codex")),
        "adj hub --new --agent codex --repo acme/widget"
    );
}

#[test]
fn a_move_seen_stopped_withdraws_a_pending_request() {
    let f = Fixture::running(&on("claude", false));
    f.ask(Some("codex")).unwrap();
    f.forget_record();
    let result = move_hub_with(
        &f.ctx,
        "codex",
        HubMoveAs::SeenStopped,
        &MovingHub {
            on_path: &|_| true,
            liveness: &|_, _| Liveness::Gone,
            stoppable: &|_| Ok(()),
            stop: &|_, _| panic!("nothing to stop"),
        },
    );
    assert!(result.is_ok());
    assert!(f.notes().request.is_none());
}

#[test]
fn a_hub_stopped_under_an_unreadable_saved_session_still_gets_its_note() {
    let f = Fixture::running(&on("claude", false));
    std::fs::write(f.ctx.state.join("sessions/acme-widget.json"), "{").unwrap();
    let (result, _) = moved(&f, "codex", HubMoveAs::Running);
    assert_eq!(result.unwrap().warning, None);
    let note = f.notes().note.unwrap();
    assert!(note.unwritten && note.saved_session_id.is_none());
}

#[test]
fn an_unreadable_saved_session_of_a_stopped_hub_keeps_nothing_and_refuses_nothing() {
    let f = Fixture::new();
    f.save(&on("codex", true));
    std::fs::write(f.ctx.state.join("sessions/acme-widget.json"), "{").unwrap();
    assert_eq!(kept_agent_of_hub(&f.ctx), Ok(None));
}

#[test]
fn a_hub_with_no_registry_name_is_on_the_program_itself_and_on_no_other_entry() {
    let f = Fixture::with(
        r#"{"repos": {}, "terminal": {"preset": "tmux"},
            "agents": {"claude-work": {"runner": "claude {prompt}", "hubRunner": "claude {prompt}"}}}"#,
    );
    f.claim(&StartedOn::from_runner("claude {prompt}"));
    f.save(&StartedOn::from_runner("claude {prompt}"));
    registry::touch_hub_session(&f.ctx.state, SLUG, "sid-saved").unwrap();
    assert!(f.ask(Some("claude")).unwrap_err().contains("already"));
    f.ask(Some("claude-work")).unwrap();
    // Named for a start, the conversation is not reopened as that other entry either.
    f.forget_record();
    assert!(matches!(
        plan(&f, Some("claude-work"), HubStart::Auto).auto,
        Some(AutoResume::Skipped(Skip::OtherAgent { .. }))
    ));
    assert!(matches!(
        plan(&f, Some("claude"), HubStart::Auto).auto,
        Some(AutoResume::Resuming { .. })
    ));
}

#[test]
fn a_reset_takes_the_choice_made_since_it_was_asked_for() {
    let mut f = Fixture::running(&on("codex", true));
    let ended = f.written_and_ended(None);
    assert_eq!(f.notes().request.unwrap().agent.as_deref(), Some("codex"));
    f.ctx.settings.roles.hub = Some(crate::kernel::config::RoleChoice {
        name: "claude".to_string(),
        source: crate::kernel::config::RoleSource::Board,
        set_aside: Vec::new(),
        unusable: None,
    });
    let (step, starts) = Pass::at(ended + 10, ended).run(&f);
    assert_eq!(step, Some(HubNoteStep::Reset));
    assert_eq!(starts, [None]);
}

#[test]
fn a_printed_command_of_the_review_hub_names_it_and_no_repository() {
    let f = Fixture::new();
    let review = registry::review_context(&f.ctx.state).unwrap();
    assert_eq!(
        hub_note_restart_command(&review.repo, Some("codex")),
        "adj hub --new --agent codex --review"
    );
}

/// Write `key` of the hub record as `value`, or take it out.
fn edit_record(f: &Fixture, key: &str, value: Option<&str>) {
    let path = f.ctx.state.join("hubs/acme-widget.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut record: serde_json::Value = serde_json::from_str(&text).unwrap();
    let fields = record.as_object_mut().unwrap();
    match value {
        Some(value) => fields.insert(key.to_string(), value.into()),
        None => fields.remove(key),
    };
    std::fs::write(&path, record.to_string()).unwrap();
}

#[test]
fn a_hub_of_another_checkout_is_neither_asked_nor_stopped() {
    let f = Fixture::running(&on("claude", false));
    let other = tempfile::tempdir().unwrap();
    let other = other.path().to_string_lossy().to_string();
    edit_record(&f, "cwd", Some(&other));
    let err = f.ask(Some("codex")).unwrap_err();
    assert!(err.contains(&other) && err.contains("from there"), "{err}");
    let (result, stops) = moved(&f, "codex", HubMoveAs::Running);
    assert!(result.unwrap_err().contains(&other));
    assert_eq!(stops, 0);
    assert!(f.untouched());
    // A record that names no checkout is not another one.
    edit_record(&f, "cwd", None);
    f.ask(Some("codex")).unwrap();
}

#[test]
fn a_hub_record_with_no_start_time_is_moved_only_once_its_process_is_gone() {
    let f = Fixture::running(&on("claude", false));
    edit_record(&f, "psStarted", None);
    for known in [
        HubMoveAs::Running,
        HubMoveAs::SeenStopped,
        HubMoveAs::BeforeStart,
    ] {
        let (result, stops) = moved(&f, "codex", known);
        assert!(result.unwrap_err().contains("no start time"), "{known:?}");
        assert_eq!(stops, 0);
        assert!(f.untouched(), "{known:?}");
    }
    let result = move_hub_with(
        &f.ctx,
        "codex",
        HubMoveAs::Running,
        &MovingHub {
            on_path: &|_| true,
            liveness: &|_, _| Liveness::Gone,
            stoppable: &|_| Ok(()),
            stop: &|_, _| panic!("nothing to stop"),
        },
    );
    assert!(!result.unwrap().was_running);
}

#[test]
fn a_kept_agent_whose_program_is_gone_is_refused_before_a_reset_asks_or_stops() {
    let f = Fixture::running(&on("elsewhere", true));
    let err = f.ask(None).unwrap_err();
    assert!(err.contains("was not found"), "{err}");
    assert!(f.untouched());
    let request = |agent: Option<&str>| registry::NoteRequest {
        agent: agent.map(str::to_string),
        ..registry::NoteRequest::default()
    };
    let missing = |_: &str| false;
    let err = preflight_refusal(&f.ctx, &request(Some("elsewhere")), &missing).unwrap_err();
    assert!(err.contains("was not found"), "{err}");
    // With nothing kept, no program is looked for.
    assert_eq!(preflight_refusal(&f.ctx, &request(None), &missing), Ok(()));
    // A board that became another clone's meanwhile does not move the hub there.
    let mut clone = f.ctx.clone();
    clone.repo.main = "/tmp/acme-widget-clone".to_string();
    let moving = registry::NoteRequest {
        moving: true,
        ..request(Some("elsewhere"))
    };
    let err = preflight_refusal(&clone, &moving, &|_| true).unwrap_err();
    assert!(err.contains("not in this checkout"), "{err}");
    assert_eq!(preflight_refusal(&f.ctx, &moving, &|_| true), Ok(()));
    // The sandbox is one at a time.
    drop(f);
    let plain = Fixture::running(&on("claude", false));
    assert!(plain.ask(None).is_ok());
}

#[test]
fn a_conversation_with_no_registry_name_keeps_the_name_of_its_own_program() {
    let f = Fixture::with(r#"{"repos": {}, "roles": {"hub": "codex"}}"#);
    f.save(&StartedOn::from_runner("claude {prompt}"));
    registry::touch_hub_session(&f.ctx.state, SLUG, "sid-saved").unwrap();
    registry::keep_one_off_hub_agent(&f.ctx.state, SLUG, "sid-saved", "claude", Some("codex"))
        .unwrap();
    for _ in 0..2 {
        let launch = plan(&f, None, HubStart::Auto);
        assert_eq!(launch.session, "sid-saved");
        assert!(matches!(launch.auto, Some(AutoResume::Resuming { .. })));
        assert_eq!(launch.started_on.one_off_agent.as_deref(), Some("claude"));
    }
}

#[test]
fn a_move_whose_window_brought_up_another_hub_is_not_done() {
    for (registered, expected) in [
        (Some(false), HubNoteStep::OtherAgent),
        (Some(true), HubNoteStep::Reset),
        (None, HubNoteStep::Reset),
    ] {
        let f = Fixture::running(&on("claude", false));
        let ended = f.written_and_ended(Some("codex"));
        let pass = Pass {
            registered,
            ..Pass::at(ended + 10, ended)
        };
        assert_eq!(pass.run(&f).0, Some(expected), "{registered:?}");
    }
    // A reset moves nothing, so nothing is waited for.
    let f = Fixture::running(&on("codex", true));
    let ended = f.written_and_ended(None);
    let pass = Pass {
        registered: Some(false),
        ..Pass::at(ended + 10, ended)
    };
    assert_eq!(pass.run(&f).0, Some(HubNoteStep::Reset));
}

#[test]
fn the_hub_that_registers_is_waited_for_and_a_stale_record_is_none() {
    let f = Fixture::new();
    let pauses = Cell::new(0);
    let waited = |liveness: Liveness, register_at: Option<u32>| {
        pauses.set(0);
        await_moved_hub_with(&f.ctx, "codex", &|_, _| liveness, &|| {
            pauses.set(pauses.get() + 1);
            if register_at == Some(pauses.get()) {
                f.claim(&on("claude", false));
            }
        })
    };
    assert_eq!(waited(Liveness::Alive, None), None);
    assert_eq!(pauses.get(), 50);
    assert_eq!(waited(Liveness::Alive, Some(3)), Some(false));
    assert_eq!(pauses.get(), 3);
    assert_eq!(waited(Liveness::Gone, None), None);
    f.forget_record();
    f.claim(&on("codex", false));
    assert_eq!(waited(Liveness::Alive, None), Some(true));
}

#[test]
fn a_nameless_conversation_is_not_reopened_by_another_program() {
    let f =
        Fixture::with(r#"{"repos": {}, "hubResumeRunner": "codex resume {sessionId} {prompt}"}"#);
    f.save(&StartedOn::from_runner("claude {prompt}"));
    registry::touch_hub_session(&f.ctx.state, SLUG, "sid-saved").unwrap();
    let mut kept = StartedOn::from_runner("claude {prompt}");
    kept.one_off_agent = Some("claude".to_string());
    // Named now, then kept with the conversation from an earlier start.
    for named in [Some("claude"), None] {
        if named.is_none() {
            f.save(&kept);
        }
        let launch = plan(&f, named, HubStart::Auto);
        assert!(launch.resumed.is_none(), "{named:?}");
        assert!(
            matches!(launch.auto, Some(AutoResume::Skipped(Skip::Unresumable(_)))),
            "{named:?}"
        );
    }
}
