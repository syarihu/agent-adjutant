//! The reset of a hub on its hub note, from the request to the restart, with the machine handed
//! in: no tmux, no process table and no row but what each test says.

use std::cell::Cell;
use std::path::PathBuf;

use super::cancel_hub_note::{cancel_hub_note_with, hub_note_messages};
use super::follow_hub_note::{Following, HubNoteGuard, follow_hub_note_with};
use super::request_hub_note::hub_note_command_flags;
use super::request_hub_note::{Asking, request_hub_note_with};
use super::start::start_hub_with;
use super::stop::stop_hub_process;
use super::{
    AutoResume, HUB_NOTE_SUBJECT, HubNoteAsked, HubNoteStep, HubNoteWithdrawn, HubRequest,
    HubStart, Planned, Skip, TabOutcome, expire_unfollowed_hub_note, plan_launch,
    withdraw_hub_note_before,
};
use crate::infra::clock::{epoch_from_stamp, now_secs};
use crate::infra::terminal::Performed;
use crate::kernel::runner;
use crate::mail::{self, Message};
use crate::registry::{
    self, AgentEvent, AgentSession, AgentStatus, Context, HookEvent, HubNoteInput, HubNotes,
    Liveness, ProcessTable,
};

struct Fixture {
    _sandbox: crate::testing::Sandbox,
    ctx: Context,
}

fn fixture_with(config: &str) -> Fixture {
    let sandbox = crate::testing::Sandbox::new(config);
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
    // A record naming this process, which is what a running hub leaves.
    registry::claim_hub(
        &ctx.state,
        &ctx.repo.slug,
        &ctx.repo.hub_name,
        &ctx.repo.main,
        false,
        None,
        None,
        None,
    )
    .unwrap();
    registry::save_hub_session(
        &ctx.state,
        &ctx.repo.slug,
        &ctx.repo.nwo,
        None,
        &ctx.repo.hub_name,
        "sid-saved",
        None,
    )
    .unwrap();
    Fixture {
        _sandbox: sandbox,
        ctx,
    }
}

fn fixture() -> Fixture {
    fixture_with(r#"{"repos": {}, "terminal": {"preset": "tmux"}}"#)
}

fn row(id: &str, status: AgentStatus, updated_at: i64) -> AgentSession {
    AgentSession {
        session_id: id.to_string(),
        status: Some(status),
        updated_at: Some(updated_at),
        ..AgentSession::default()
    }
}

fn woken() -> Option<Result<Performed, String>> {
    Some(Ok(Performed {
        description: "woken".to_string(),
        script: String::new(),
        ran: true,
        screen: false,
        seen: None,
    }))
}

fn held() -> Option<Result<Performed, String>> {
    Some(Ok(Performed {
        description: "a question is open".to_string(),
        script: String::new(),
        ran: false,
        screen: true,
        seen: None,
    }))
}

impl Fixture {
    fn notes(&self) -> HubNotes {
        registry::hub_notes(&self.ctx.state, &self.ctx.repo.slug).unwrap()
    }

    fn messages(&self) -> Vec<mail::Entry> {
        mail::pending(&self.ctx.state, &self.ctx.repo.slug).messages
    }

    fn file(&self) -> PathBuf {
        self.ctx.state.join("hub-notes/acme-widget.json")
    }

    fn ask_as(
        &self,
        liveness: Liveness,
        stoppable: bool,
        session: Option<&str>,
        held_back: bool,
    ) -> Result<HubNoteAsked, String> {
        request_hub_note_with(
            &self.ctx,
            None,
            &Asking {
                stoppable: &|_| match stoppable {
                    true => Ok(()),
                    false => Err("the hub is not in a tmux pane".to_string()),
                },
                row: &|| session.map(|id| row(id, AgentStatus::Done, now_secs() - 100)),
                liveness: &|_, _| liveness,
                wake: &|subject| {
                    assert_eq!(subject, HUB_NOTE_SUBJECT);
                    if held_back { held() } else { woken() }
                },
                on_path: &|_| true,
            },
        )
    }

    fn ask(&self) -> HubNoteAsked {
        self.ask_as(Liveness::Alive, true, Some("s1"), false)
            .unwrap()
    }

    fn write(&self) -> i64 {
        let pending = self.notes().request.map(|r| r.id);
        registry::write_hub_note(
            &self.ctx.state,
            &self.ctx.repo.slug,
            HubNoteInput {
                next: Some("merge".to_string()),
                ..HubNoteInput::default()
            },
            Some("s1"),
            pending.as_deref(),
        )
        .unwrap();
        epoch_from_stamp(&self.notes().note.unwrap().written_at).unwrap()
    }

    /// Ask, write, and let one pass see the turn end; gives back when it ended.
    fn written_and_ended(&self) -> i64 {
        self.ask();
        let ended = self.write();
        assert_eq!(
            Pass::at(ended, row("s1", AgentStatus::Done, ended)).run(self),
            None
        );
        assert!(self.notes().request.unwrap().turn_ended_at.is_some());
        ended
    }
}

/// One pass of the job: what the machine says, and what was done to it.
struct Pass {
    now: i64,
    row: Option<AgentSession>,
    old_hub: Liveness,
    guard: bool,
    preflight: Result<(), String>,
    /// What the row says from the `again_from`th read on, when that differs.
    again: Option<Option<AgentSession>>,
    again_from: usize,
    reads: Cell<usize>,
    stop: Result<Option<bool>, String>,
    /// What the old hub's process is after a stop that failed.
    after_stop: Liveness,
    start: Result<(), String>,
    /// The agent the last start was given.
    started_on: std::cell::RefCell<Option<String>>,
    /// Whether the start finds a hub already up instead of opening one.
    already_running: bool,
    /// The messages waiting when the new hub was started.
    inbox_at_start: std::cell::RefCell<Vec<String>>,
    stops: Cell<usize>,
    starts: Cell<usize>,
    wakes: Cell<usize>,
    opened: std::rc::Rc<Cell<bool>>,
}

impl Pass {
    fn at(now: i64, row: AgentSession) -> Pass {
        Pass {
            now,
            row: Some(row),
            old_hub: Liveness::Alive,
            guard: true,
            preflight: Ok(()),
            again: None,
            again_from: 2,
            reads: Cell::new(0),
            stop: Ok(Some(true)),
            after_stop: Liveness::Alive,
            start: Ok(()),
            started_on: Default::default(),
            already_running: false,
            inbox_at_start: Default::default(),
            stops: Cell::new(0),
            starts: Cell::new(0),
            wakes: Cell::new(0),
            opened: Default::default(),
        }
    }

    fn run(&self, f: &Fixture) -> Option<HubNoteStep> {
        follow_hub_note_with(
            &f.ctx,
            &Following {
                now: self.now,
                row: &|| {
                    self.reads.set(self.reads.get() + 1);
                    match &self.again {
                        Some(again) if self.reads.get() >= self.again_from => again.clone(),
                        _ => self.row.clone(),
                    }
                },
                preflight: &|_| self.preflight.clone(),
                liveness: &|_, _| match self.stops.get() {
                    0 => self.old_hub,
                    _ => self.after_stop,
                },
                wake: &|_| {
                    self.wakes.set(self.wakes.get() + 1);
                    woken()
                },
                guard: &|| {
                    if !self.guard {
                        return Err("restarting".to_string());
                    }
                    let opened = self.opened.clone();
                    Ok(Box::new(move |o| opened.set(o)) as HubNoteGuard)
                },
                stop: &|pid, _| {
                    assert_eq!(pid, std::process::id(), "the process the request asked");
                    self.stops.set(self.stops.get() + 1);
                    self.stop.clone()
                },
                start: &|agent| {
                    self.starts.set(self.starts.get() + 1);
                    *self.started_on.borrow_mut() = agent.map(str::to_string);
                    *self.inbox_at_start.borrow_mut() =
                        f.messages().into_iter().map(|m| m.kind).collect();
                    if self.already_running {
                        return Ok(TabOutcome::AlreadyRunning(registry::hub_status(
                            &f.ctx.state,
                            &f.ctx.repo.slug,
                            &f.ctx.repo.hub_name,
                        )));
                    }
                    self.start.clone().map(|()| {
                        TabOutcome::Opened(Performed {
                            description: "started".to_string(),
                            script: String::new(),
                            ran: true,
                            screen: false,
                            seen: None,
                        })
                    })
                },
                registered: &|_| None,
            },
        )
        .map(|pass| pass.step)
    }

    fn untouched(&self) -> bool {
        self.stops.get() == 0 && self.starts.get() == 0
    }
}

// ── asking ───────────────────────────────────────────────────────

#[test]
fn a_request_that_cannot_be_made_is_refused_before_anything_is_written() {
    {
        let f = fixture_with(r#"{"repos": {}, "terminal": {"preset": "iterm2"}}"#);
        let err = f.ask_as(Liveness::Alive, true, Some("s1"), false);
        assert!(err.unwrap_err().contains("tmux"));
        assert!(!f.file().exists() && f.messages().is_empty());
    }
    let f = fixture();
    for (why, got) in [
        ("no hub", f.ask_as(Liveness::Gone, true, Some("s1"), false)),
        (
            "cannot tell",
            f.ask_as(Liveness::CannotTell, true, Some("s1"), false),
        ),
        (
            "not in a tmux pane",
            f.ask_as(Liveness::Alive, false, Some("s1"), false),
        ),
        ("ledger", f.ask_as(Liveness::Alive, true, None, false)),
    ] {
        let err = got.unwrap_err();
        assert!(err.contains(why) || why == "cannot tell", "{why}: {err}");
        assert!(!f.file().exists() && f.messages().is_empty(), "{why}");
    }
    f.ask();
    let err = f.ask_as(Liveness::Alive, true, Some("s1"), false);
    assert!(err.unwrap_err().contains("already asked"));
    assert_eq!(f.messages().len(), 1);
}

#[test]
fn a_request_records_the_hub_and_leaves_one_self_contained_message() {
    let f = fixture();
    let asked = f.ask_as(Liveness::Alive, true, Some("s1"), true).unwrap();
    assert_eq!(asked.why.as_deref(), Some("a question is open"));
    assert!(!asked.woken);
    let request = f.notes().request.unwrap();
    assert_eq!(request.session_id, "s1");
    assert_eq!(request.pid, std::process::id());
    assert!(request.wake_tried_at.is_some() && request.woken_at.is_none());
    assert_eq!(request.wake_note.as_deref(), Some("a question is open"));
    let messages = f.messages();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].kind, "hub-note");
    assert_eq!(Some(&messages[0].name), request.message.as_ref());
    assert_eq!(
        hub_note_messages(&f.ctx.state, &f.ctx.repo.slug, &request.id),
        [messages[0].name.clone()]
    );
    assert!(mail::should_wake_hub(
        &messages[0].from,
        &f.ctx.repo.hub_name,
        &messages[0].kind,
        &messages[0].subject
    ));
    let body = mail::read(&f.ctx.state, &f.ctx.repo.slug, &messages[0].name).unwrap();
    for part in [
        "adj hub-note write --repo",
        "with a file-writing tool",
        "/tmp/acme-widget/.claude/hub-note-adjutant-acme-widget.json",
        "Do not start on other inbox messages",
        "write it again",
        "let a short one finish",
        "If it says to end your turn now",
        "If it says the request was taken back, carry on",
        "tell the person what it said",
        "the board does not stop you while one runs",
        &format!("--request {}", request.id),
        "adj skill adj-hub --section hub-note",
    ] {
        assert!(body.contains(part), "{part}: {body}");
    }
}

#[test]
fn a_request_whose_message_cannot_be_left_is_taken_back() {
    let f = fixture();
    // A file where the inbox goes.
    std::fs::create_dir_all(f.ctx.state.join("inbox")).unwrap();
    std::fs::write(f.ctx.state.join("inbox/acme-widget"), "").unwrap();
    assert!(f.ask_as(Liveness::Alive, true, Some("s1"), false).is_err());
    assert!(f.notes().request.is_none());
}

// ── from the note to the new hub ─────────────────────────────────

#[test]
fn a_hub_is_stopped_and_started_once_the_turn_that_wrote_the_note_has_settled() {
    let f = fixture();
    let ended = f.written_and_ended();
    let done = row("s1", AgentStatus::Done, ended);

    // Not yet ten seconds, or a restart already going on.
    let early = Pass::at(ended + 9, done.clone());
    assert_eq!(early.run(&f), None);
    assert!(early.untouched());
    let held_off = Pass {
        guard: false,
        ..Pass::at(ended + 10, done.clone())
    };
    assert_eq!(held_off.run(&f), None);
    assert!(held_off.untouched() && f.notes().request.unwrap().stopping_at.is_none());

    let pass = Pass::at(ended + 10, done);
    assert_eq!(pass.run(&f), Some(HubNoteStep::Reset));
    assert_eq!((pass.stops.get(), pass.starts.get()), (1, 1));
    assert!(pass.opened.get());
    let notes = f.notes();
    assert!(notes.request.is_none());
    assert_eq!(notes.last_ended.unwrap().why, registry::ENDED_DONE);
    let note = notes.note.unwrap();
    assert!(note.stopped_at.is_some());
    assert_eq!(note.saved_session_id.as_deref(), Some("sid-saved"));
    assert!(f.messages().is_empty(), "the board acks the request");
}

#[test]
fn nothing_is_stopped_on_a_turn_that_is_not_over() {
    let f = fixture();
    f.ask();
    let written = f.write();
    let busy = AgentSession {
        subagents: vec![serde_json::from_value(serde_json::json!({"id": "a"})).unwrap()],
        ..row("s1", AgentStatus::Done, written)
    };
    for row in [
        row("s1", AgentStatus::Running, written),
        row("s1", AgentStatus::Waiting, written),
        row("s1", AgentStatus::Done, written - 100),
        busy,
    ] {
        let pass = Pass::at(written + 60, row);
        assert_eq!(pass.run(&f), None);
        assert!(pass.untouched() && f.notes().request.unwrap().turn_ended_at.is_none());
    }
}

#[test]
fn a_turn_that_starts_between_the_two_reads_stops_nothing() {
    let f = fixture();
    let ended = f.written_and_ended();
    let pass = Pass {
        again: Some(Some(row("s1", AgentStatus::Running, ended + 10))),
        ..Pass::at(ended + 10, row("s1", AgentStatus::Done, ended))
    };
    assert_eq!(pass.run(&f), None);
    assert!(pass.untouched() && f.notes().request.unwrap().stopping_at.is_none());
}

#[test]
fn a_hub_that_could_not_be_started_again_is_not_stopped() {
    let f = fixture();
    let ended = f.written_and_ended();
    let pass = Pass {
        preflight: Err("tmux is not installed".to_string()),
        ..Pass::at(ended + 10, row("s1", AgentStatus::Done, ended))
    };
    assert_eq!(
        pass.run(&f),
        Some(HubNoteStep::StopFailed("tmux is not installed".to_string()))
    );
    let notes = f.notes();
    assert!(pass.untouched() && notes.request.unwrap().stopping_at.is_none());
    assert!(notes.note.unwrap().stopped_at.is_none());
}

#[test]
fn a_later_turn_puts_the_note_out_of_date_and_the_hub_is_asked_again() {
    for later in [
        |ended| row("s1", AgentStatus::Running, ended + 20),
        // A turn interrupted at a permission prompt.
        |ended| row("s1", AgentStatus::Waiting, ended + 20),
        |ended| row("s1", AgentStatus::Done, ended + 20),
        |ended| row("s1", AgentStatus::Failed, ended + 20),
    ] {
        let f = fixture();
        let ended = f.written_and_ended();
        // The hub acked the message it was given.
        let name = f.messages()[0].name.clone();
        mail::ack(&f.ctx.state, &f.ctx.repo.slug, &name).unwrap();

        let pass = Pass::at(ended + 30, later(ended));
        assert_eq!(pass.run(&f), Some(HubNoteStep::AskedAgain));
        assert!(pass.untouched());
        let request = f.notes().request.unwrap();
        assert!(request.written_at.is_none() && request.turn_ended_at.is_none());
        assert!(request.woken_at.is_none());
        assert_eq!(f.messages().len(), 1, "left again");
        // And woken once the turn is over.
        let next = Pass::at(ended + 40, row("s1", AgentStatus::Done, ended + 20));
        assert_eq!(next.run(&f), Some(HubNoteStep::Woken));
        assert_eq!(next.wakes.get(), 1);
    }
}

/// An idle notification and a status line draw are not turns: neither moves a row that is done,
/// and a row left `idle` later by a notification does not put the note out of date.
#[test]
fn an_idle_notification_or_a_draw_is_not_a_later_turn() {
    let f = fixture();
    let ended = f.written_and_ended();
    let event = |hook: HookEvent, at: i64| AgentEvent {
        agent: "claude".to_string(),
        session_id: "s1".to_string(),
        hook,
        agent_id: None,
        agent_type: None,
        cwd: None,
        summary: None,
        pid: None,
        config_dir: None,
        turn_texts: Vec::new(),
        at,
        prompt_id: None,
    };
    let table = ProcessTable::snapshot();
    let record = |hook, at| {
        registry::record_agent_event_with(&f.ctx.state, &event(hook, at), &table).unwrap();
        registry::agent_sessions_with(&f.ctx.state, &table)
            .unwrap()
            .into_iter()
            .find(|row| row.session_id == "s1")
            .unwrap()
    };
    record(
        HookEvent::UserPromptSubmit {
            typed: false,
            prompt: None,
        },
        ended - 5,
    );
    record(HookEvent::Stop { message: None }, ended);
    record(
        HookEvent::Notification {
            kind: Some("idle_prompt".to_string()),
            message: None,
        },
        ended + 70,
    );
    let row = record(
        HookEvent::StatusLine {
            model: Some("m".to_string()),
            context_percent: Some(80.0),
            limits: None,
            status: None,
            subagents: None,
        },
        ended + 80,
    );
    assert_eq!(row.updated_at, Some(ended));

    let waited = Pass::at(ended + 5, AgentSession { ..row.clone() });
    assert_eq!(waited.run(&f), None);
    // A row a notification set waiting and an idle prompt set idle again.
    let notified = AgentSession {
        status: Some(AgentStatus::Idle),
        updated_at: Some(ended + 90),
        ..row
    };
    assert_eq!(
        Pass::at(ended + 120, notified).run(&f),
        Some(HubNoteStep::Reset)
    );
}

#[test]
fn a_note_read_meanwhile_is_asked_for_again() {
    let f = fixture();
    let ended = f.written_and_ended();
    let written = f.notes().note.unwrap().written_at;
    registry::ack_hub_note(&f.ctx.state, &f.ctx.repo.slug, &written).unwrap();
    let pass = Pass::at(ended + 30, row("s1", AgentStatus::Done, ended));
    assert_eq!(pass.run(&f), Some(HubNoteStep::AskedAgain));
    assert!(pass.untouched());
}

#[test]
fn a_wake_held_at_the_request_is_retried_once_a_minute_while_no_turn_runs() {
    let f = fixture();
    f.ask_as(Liveness::Alive, true, Some("s1"), true).unwrap();
    let now = now_secs();
    let idle = row("s1", AgentStatus::Done, now - 100);
    assert_eq!(Pass::at(now + 30, idle.clone()).run(&f), None);
    let busy = Pass::at(now + 90, row("s1", AgentStatus::Running, now));
    assert_eq!(busy.run(&f), None);
    assert_eq!(busy.wakes.get(), 0);
    let due = Pass::at(now + 90, idle.clone());
    assert_eq!(due.run(&f), Some(HubNoteStep::Woken));
    // A wake that happened stops the tries.
    let after = Pass::at(now + 300, idle);
    assert_eq!(after.run(&f), None);
    assert_eq!(after.wakes.get(), 0);
}

// ── taking it back ───────────────────────────────────────────────

fn a_report_waits(f: &Fixture) {
    mail::post_to_hub_with_wake(
        &f.ctx,
        &Message {
            from: "worker".to_string(),
            subject: "done".to_string(),
            body: "b".to_string(),
            ..Message::default()
        },
        Some(false),
    )
    .unwrap();
}

#[test]
fn the_deadline_takes_the_request_back_and_stops_nothing() {
    for written in [false, true] {
        let f = fixture();
        f.ask();
        if written {
            f.write();
            a_report_waits(&f);
        }
        let now = now_secs();
        let status = row("s1", AgentStatus::Done, now);
        let pass = Pass::at(now + registry::HUB_NOTE_WAIT_SECS, status);
        let because = match written {
            true => HubNoteWithdrawn::NotStopped,
            false => HubNoteWithdrawn::NotWritten,
        };
        assert_eq!(pass.run(&f), Some(HubNoteStep::Withdrawn(because)));
        assert!(pass.untouched());
        // The held wake is made, and only when one was held.
        assert_eq!(pass.wakes.get(), usize::from(written));
        let notes = f.notes();
        assert!(notes.request.is_none());
        assert_eq!(notes.note.is_some(), written);
        assert!(notes.note.is_none_or(|n| n.stopped_at.is_none()));
        assert_eq!(f.messages().len(), usize::from(written), "the report");
    }
}

#[test]
fn a_hub_that_is_gone_or_another_session_or_process_takes_the_request_back() {
    let now = now_secs();
    {
        let f = fixture();
        f.ask();
        let pass = Pass {
            old_hub: Liveness::Gone,
            ..Pass::at(now, row("s1", AgentStatus::Done, now))
        };
        assert_eq!(
            pass.run(&f),
            Some(HubNoteStep::Withdrawn(HubNoteWithdrawn::HubGone))
        );
        assert!(pass.untouched() && f.messages().is_empty());
    }
    {
        let f = fixture();
        f.ask();
        let pass = Pass::at(now, row("s2", AgentStatus::Done, now));
        assert_eq!(
            pass.run(&f),
            Some(HubNoteStep::Withdrawn(HubNoteWithdrawn::OtherSession))
        );
        assert!(pass.untouched());
    }
    {
        let f = fixture();
        f.ask();
        // The process asked is another than the one the record names now.
        let text = std::fs::read_to_string(f.file()).unwrap();
        let text = text.replace(
            &format!("\"pid\": {}", std::process::id()),
            "\"pid\": 999999",
        );
        std::fs::write(f.file(), text).unwrap();
        let pass = Pass::at(now, row("s1", AgentStatus::Done, now));
        assert_eq!(
            pass.run(&f),
            Some(HubNoteStep::Withdrawn(HubNoteWithdrawn::OtherSession))
        );
    }
}

#[test]
fn a_hub_whose_record_was_cleared_is_not_stopped_or_started() {
    let f = fixture();
    let ended = f.written_and_ended();
    std::fs::remove_file(f.ctx.state.join("hubs/acme-widget.json")).unwrap();
    let pass = Pass::at(ended + 10, row("s1", AgentStatus::Done, ended));
    assert_eq!(
        pass.run(&f),
        Some(HubNoteStep::Withdrawn(HubNoteWithdrawn::HubGone))
    );
    assert!(pass.untouched());
}

#[test]
fn a_hub_that_cannot_be_told_waits_for_the_deadline() {
    let f = fixture();
    let ended = f.written_and_ended();
    let pass = Pass {
        old_hub: Liveness::CannotTell,
        ..Pass::at(ended + 60, row("s1", AgentStatus::Done, ended))
    };
    assert_eq!(pass.run(&f), None);
    assert!(pass.untouched() && f.notes().request.is_some());
}

#[test]
fn a_cancel_takes_the_request_back_until_the_hub_is_being_stopped() {
    let f = fixture();
    assert!(cancel_hub_note_with(&f.ctx, &|_| woken()).is_err());
    f.ask();
    let wakes = Cell::new(0);
    let wake = |_: &str| {
        wakes.set(wakes.get() + 1);
        woken()
    };
    cancel_hub_note_with(&f.ctx, &wake).unwrap();
    assert!(f.notes().request.is_none() && f.messages().is_empty());
    assert_eq!(wakes.get(), 0);

    f.ask();
    f.write();
    a_report_waits(&f);
    cancel_hub_note_with(&f.ctx, &wake).unwrap();
    assert_eq!(wakes.get(), 1);

    f.ask();
    f.write();
    let request = f.notes().request.unwrap();
    registry::claim_hub_note_stop(
        &f.ctx.state,
        &f.ctx.repo.slug,
        &request.id,
        "s1",
        &request.written_at.unwrap(),
        None,
    )
    .unwrap();
    for refused in [
        cancel_hub_note_with(&f.ctx, &wake),
        withdraw_hub_note_before(&f.ctx),
    ] {
        assert!(refused.unwrap_err().contains("already being reset"));
    }
}

#[test]
fn a_plain_stop_withdraws_first_and_an_unreadable_file_does_not_stand_in_its_way() {
    let f = fixture();
    withdraw_hub_note_before(&f.ctx).unwrap();
    f.ask();
    withdraw_hub_note_before(&f.ctx).unwrap();
    assert!(f.notes().request.is_none() && f.messages().is_empty());
    std::fs::write(f.file(), "{ not json").unwrap();
    withdraw_hub_note_before(&f.ctx).unwrap();
    let now = now_secs();
    let pass = Pass::at(now, row("s1", AgentStatus::Done, now));
    assert!(matches!(pass.run(&f), Some(HubNoteStep::Failed(_))));
    assert!(pass.untouched());
}

// ── a stop or a start that fails ─────────────────────────────────

#[test]
fn a_stop_that_fails_lets_go_and_is_tried_again() {
    let f = fixture();
    let ended = f.written_and_ended();
    let done = row("s1", AgentStatus::Done, ended);
    let failing = Pass {
        stop: Err("no pane".to_string()),
        ..Pass::at(ended + 10, done.clone())
    };
    assert_eq!(
        failing.run(&f),
        Some(HubNoteStep::StopFailed("no pane".to_string()))
    );
    assert_eq!(failing.starts.get(), 0);
    let notes = f.notes();
    assert!(notes.request.unwrap().stopping_at.is_none());
    assert!(notes.note.unwrap().stopped_at.is_none());
    assert_eq!(Pass::at(ended + 20, done).run(&f), Some(HubNoteStep::Reset));
}

#[test]
fn a_stop_that_fails_after_the_hub_is_gone_still_owes_the_start() {
    let f = fixture();
    let ended = f.written_and_ended();
    let pass = Pass {
        stop: Err("closed the pane, but".to_string()),
        after_stop: Liveness::Gone,
        ..Pass::at(ended + 10, row("s1", AgentStatus::Done, ended))
    };
    assert_eq!(pass.run(&f), Some(HubNoteStep::Reset));
    assert_eq!(pass.starts.get(), 1);
}

#[test]
fn a_start_that_fails_ends_the_request_and_keeps_the_note() {
    let f = fixture();
    let ended = f.written_and_ended();
    let pass = Pass {
        start: Err("no tmux".to_string()),
        ..Pass::at(ended + 10, row("s1", AgentStatus::Done, ended))
    };
    assert_eq!(
        pass.run(&f),
        Some(HubNoteStep::StartFailed("no tmux".to_string()))
    );
    assert_eq!(pass.starts.get(), 1);
    let notes = f.notes();
    assert!(notes.request.is_none() && notes.note.unwrap().stopped_at.is_some());
    assert_eq!(notes.last_ended.unwrap().why, registry::ENDED_START_FAILED);
    assert!(f.messages().is_empty());
}

#[test]
fn a_resident_restarted_between_the_stop_and_the_start_pays_what_it_owes() {
    let claimed = || {
        let f = fixture();
        f.written_and_ended();
        let request = f.notes().request.unwrap();
        registry::claim_hub_note_stop(
            &f.ctx.state,
            &f.ctx.repo.slug,
            &request.id,
            "s1",
            &request.written_at.unwrap(),
            Some("sid-saved"),
        )
        .unwrap();
        f
    };
    let now = now_secs();
    let pass = |at, old_hub| Pass {
        old_hub,
        ..Pass::at(at, row("s1", AgentStatus::Done, now))
    };
    {
        let f = claimed();
        // The hub's record goes with the hub.
        std::fs::remove_file(f.ctx.state.join("hubs/acme-widget.json")).unwrap();
        let recent = pass(now + 30, Liveness::Gone);
        assert_eq!(recent.run(&f), Some(HubNoteStep::Reset));
        assert_eq!((recent.stops.get(), recent.starts.get()), (0, 1));
    }
    {
        let f = claimed();
        std::fs::remove_file(f.ctx.state.join("hubs/acme-widget.json")).unwrap();
        let old = pass(now + 3 * 60, Liveness::Gone);
        assert!(matches!(old.run(&f), Some(HubNoteStep::StartFailed(_))));
        assert!(old.untouched() && f.notes().request.is_none());
    }
    {
        // Not stopped after all.
        let f = claimed();
        let alive = pass(now + 30, Liveness::Alive);
        assert_eq!(alive.run(&f), None);
        assert!(alive.untouched());
        assert!(f.notes().request.unwrap().stopping_at.is_none());
    }
}

// ── what the next hub is told ────────────────────────────────────

fn plan(f: &Fixture, start: HubStart) -> super::Launch {
    std::fs::remove_file(f.ctx.state.join("hubs/acme-widget.json")).ok();
    let request = HubRequest {
        start,
        dashboard: None,
        extra: Vec::new(),
    };
    match plan_launch(&f.ctx, &request).unwrap() {
        Planned::Launch(launch) => launch,
        Planned::Running(_) => panic!("no hub is running"),
    }
}

fn told(launch: &super::Launch, prompt: &str) -> bool {
    launch
        .command
        .contains(&crate::infra::template::sh_quote(prompt))
}

#[test]
fn a_fresh_hub_is_told_of_the_note_and_which_kind_it_is() {
    let f = fixture();
    assert!(told(&plan(&f, HubStart::New), runner::HUB_STARTUP_PROMPT));
    f.write();
    assert!(told(
        &plan(&f, HubStart::New),
        runner::HUB_NOTE_WENT_ON_PROMPT
    ));
    // A resumed conversation is not told.
    assert!(told(&plan(&f, HubStart::Resume), runner::HUB_RESUME_PROMPT));

    let request = |id: &str| registry::NoteRequest {
        id: id.to_string(),
        session_id: "s1".to_string(),
        ..registry::NoteRequest::default()
    };
    registry::begin_hub_note_request(&f.ctx.state, &f.ctx.repo.slug, request("r1")).unwrap();
    f.write();
    let written = f.notes().note.unwrap().written_at;
    registry::claim_hub_note_stop(
        &f.ctx.state,
        &f.ctx.repo.slug,
        "r1",
        "s1",
        &written,
        Some("sid-saved"),
    )
    .unwrap();
    assert!(told(
        &plan(&f, HubStart::New),
        runner::HUB_NOTE_STOPPED_PROMPT
    ));

    // A plain start does not reopen the conversation the reset was to leave.
    registry::touch_hub_session(&f.ctx.state, &f.ctx.repo.slug, "sid-saved").unwrap();
    let launch = plan(&f, HubStart::Auto);
    assert_eq!(launch.auto, Some(AutoResume::Skipped(Skip::HubNote)));
    assert!(launch.resumed.is_none());
    assert!(told(&launch, runner::HUB_NOTE_STOPPED_PROMPT));

    std::fs::write(f.file(), "{ not json").unwrap();
    let launch = plan(&f, HubStart::New);
    assert!(launch.note_unreadable.is_some());
    assert!(told(&launch, runner::HUB_STARTUP_PROMPT));
}

#[test]
fn a_conversation_other_than_the_one_stopped_on_the_note_is_still_resumed() {
    let f = fixture();
    let request = registry::NoteRequest {
        id: "r1".to_string(),
        session_id: "s1".to_string(),
        ..registry::NoteRequest::default()
    };
    registry::begin_hub_note_request(&f.ctx.state, &f.ctx.repo.slug, request).unwrap();
    f.write();
    let written = f.notes().note.unwrap().written_at;
    registry::claim_hub_note_stop(
        &f.ctx.state,
        &f.ctx.repo.slug,
        "r1",
        "s1",
        &written,
        Some("an-older-one"),
    )
    .unwrap();
    registry::touch_hub_session(&f.ctx.state, &f.ctx.repo.slug, "sid-saved").unwrap();
    assert!(matches!(
        plan(&f, HubStart::Auto).auto,
        Some(AutoResume::Resuming { .. })
    ));
}

// ── the wake held for the note ───────────────────────────────────

#[test]
fn nothing_is_typed_into_a_hub_that_has_written_its_note() {
    // A hook, so that a wake that is not held runs `true` and reaches no terminal.
    let f = fixture_with(r#"{"repos": {}, "hubWake": "true", "terminal": {"preset": "tmux"}}"#);
    let table = ProcessTable::snapshot();
    let pid = std::process::id();
    let status = registry::hub_status(&f.ctx.state, &f.ctx.repo.slug, &f.ctx.repo.hub_name);
    assert!(status.present, "the fixture's record is this process");
    let event = AgentEvent {
        agent: "claude".to_string(),
        session_id: "sid-saved".to_string(),
        hook: HookEvent::SessionStart,
        agent_id: None,
        agent_type: None,
        cwd: None,
        summary: None,
        pid: Some(pid),
        config_dir: None,
        turn_texts: Vec::new(),
        at: now_secs(),
        prompt_id: None,
    };
    registry::record_agent_event_with(&f.ctx.state, &event, &table).unwrap();
    assert!(mail::wake_hub(&f.ctx, "s").unwrap().unwrap().ran);

    let request = registry::NoteRequest {
        id: "r1".to_string(),
        session_id: "sid-saved".to_string(),
        requested_at: crate::infra::clock::utc_stamp(now_secs()),
        ..registry::NoteRequest::default()
    };
    registry::begin_hub_note_request(&f.ctx.state, &f.ctx.repo.slug, request).unwrap();
    assert!(mail::wake_hub(&f.ctx, "s").unwrap().unwrap().ran);
    registry::write_hub_note(
        &f.ctx.state,
        &f.ctx.repo.slug,
        HubNoteInput {
            next: Some("x".to_string()),
            ..HubNoteInput::default()
        },
        Some("sid-saved"),
        Some("r1"),
    )
    .unwrap();
    let held = mail::wake_hub(&f.ctx, "s").unwrap().unwrap();
    assert!(!held.ran && held.screen);
    assert!(
        held.description.contains("hub note"),
        "{}",
        held.description
    );
}

// ── a hub that is not the one asked ──────────────────────────────

#[test]
fn a_stop_meant_for_a_process_closes_nothing_at_an_address_that_is_another_s() {
    let f = fixture();
    let record = f.ctx.state.join("hubs/acme-widget.json");
    let before = std::fs::read_to_string(&record).unwrap();
    let started = match registry::read_hub_record(&f.ctx.state, &f.ctx.repo.slug) {
        registry::Recorded::Found(r) => r.ps_started.unwrap(),
        _ => panic!("the fixture's record"),
    };
    // Another process is recorded than the one meant: nothing is looked up or closed.
    for (pid, started) in [(999_999, started.as_str()), (std::process::id(), "other")] {
        assert_eq!(stop_hub_process(&f.ctx, pid, started), Ok(None));
        assert_eq!(std::fs::read_to_string(&record).unwrap(), before);
    }
    // Cleared while the process still runs.
    std::fs::remove_file(&record).unwrap();
    assert_eq!(
        stop_hub_process(&f.ctx, std::process::id(), &started),
        Ok(None)
    );
}

#[test]
fn a_hub_that_registered_before_the_stop_is_left_alone() {
    let f = fixture();
    let ended = f.written_and_ended();
    let pass = Pass {
        stop: Ok(None),
        ..Pass::at(ended + 10, row("s1", AgentStatus::Done, ended))
    };
    assert_eq!(
        pass.run(&f),
        Some(HubNoteStep::Withdrawn(HubNoteWithdrawn::OtherSession))
    );
    assert_eq!(pass.starts.get(), 0);
    let notes = f.notes();
    assert!(notes.request.is_none() && notes.note.unwrap().stopped_at.is_none());
}

#[test]
fn a_second_turn_before_the_first_end_was_seen_puts_the_note_out_of_date() {
    for status in [AgentStatus::Running, AgentStatus::Waiting] {
        let f = fixture();
        f.ask();
        let written = f.write();
        // The command that wrote the note, running again after a permission prompt.
        let same = Pass::at(written + 5, row("s1", status.clone(), written + 1));
        assert_eq!(same.run(&f), None);
        let later = Pass::at(written + 30, row("s1", status, written + 20));
        assert_eq!(later.run(&f), Some(HubNoteStep::AskedAgain));
        assert!(later.untouched() && f.notes().request.unwrap().written_at.is_none());
    }
}

// ── a request nothing can follow ─────────────────────────────────

#[test]
fn a_request_whose_board_cannot_be_opened_still_ends() {
    let expire = |f: &Fixture, at| expire_unfollowed_hub_note(&f.ctx.state, &f.ctx.repo.slug, at);
    {
        let f = fixture();
        assert_eq!(expire(&f, now_secs()), None);
        f.ask();
        assert_eq!(expire(&f, now_secs()), None);
        let line = expire(&f, now_secs() + registry::HUB_NOTE_WAIT_SECS);
        assert!(line.unwrap().unwrap().contains("not-written"));
        assert!(f.notes().request.is_none() && f.messages().is_empty());
    }
    let f = fixture();
    f.written_and_ended();
    let request = f.notes().request.unwrap();
    registry::claim_hub_note_stop(
        &f.ctx.state,
        &f.ctx.repo.slug,
        &request.id,
        "s1",
        &request.written_at.unwrap(),
        None,
    )
    .unwrap();
    // Claimed: left alone while a start is still owed, whatever the deadline.
    assert_eq!(expire(&f, now_secs() + 30), None);
    let line = expire(&f, now_secs() + 3 * 60);
    assert!(line.unwrap().unwrap().contains("start-failed"));
    assert!(f.notes().request.is_none());
}

#[test]
fn a_request_with_no_readable_time_or_a_claim_nobody_can_judge_does_not_stay_for_good() {
    let f = fixture();
    let request = registry::NoteRequest {
        id: "r1".to_string(),
        requested_at: "garbled".to_string(),
        session_id: "s1".to_string(),
        pid: std::process::id(),
        ps_started: match registry::read_hub_record(&f.ctx.state, &f.ctx.repo.slug) {
            registry::Recorded::Found(record) => record.ps_started.unwrap(),
            _ => panic!("the fixture's record"),
        },
        ..registry::NoteRequest::default()
    };
    registry::begin_hub_note_request(&f.ctx.state, &f.ctx.repo.slug, request).unwrap();
    let pass = Pass::at(now_secs(), row("s1", AgentStatus::Done, now_secs()));
    assert_eq!(
        pass.run(&f),
        Some(HubNoteStep::Withdrawn(HubNoteWithdrawn::NotWritten))
    );

    f.written_and_ended();
    let request = f.notes().request.unwrap();
    registry::claim_hub_note_stop(
        &f.ctx.state,
        &f.ctx.repo.slug,
        &request.id,
        "s1",
        &request.written_at.unwrap(),
        None,
    )
    .unwrap();
    let late = Pass {
        old_hub: Liveness::CannotTell,
        ..Pass::at(
            now_secs() + 3 * 60,
            row("s1", AgentStatus::Done, now_secs()),
        )
    };
    assert_eq!(late.run(&f), None);
    assert!(f.notes().request.unwrap().stopping_at.is_none());
}

// ── what the hub is told ─────────────────────────────────────────

/// The note is read before the turn that "On startup" ends, and the sub-agents the board waits
/// for are not said to end with the session.
#[test]
fn the_procedure_and_the_prompts_agree_with_the_board() {
    let prompt = crate::kernel::prompts::find("adj-hub").unwrap();
    let section = crate::kernel::prompts::parts(prompt)
        .1
        .into_iter()
        .find(|s| s.id == "hub-note")
        .unwrap()
        .text;
    for part in [
        "let a short one finish",
        "board does not",
        "--request",
        "Go by what the command answers",
        "carry on with the inbox",
        "Do steps 1 to 4 of \"On startup\"",
        "Only then step 5 of \"On startup\"",
    ] {
        assert!(section.contains(part), "{part}");
    }
    assert!(!section.contains("sub-agents end with this session"));
    for text in [
        runner::HUB_NOTE_STOPPED_PROMPT,
        runner::HUB_NOTE_WENT_ON_PROMPT,
    ] {
        let at = |part: &str| text.find(part).unwrap_or_else(|| panic!("{part}: {text}"));
        assert!(at("steps 1 to 4") < at("--section hub-note"));
        assert!(at("--section hub-note") < at("only then do step 5"));
        assert!(!text.contains("after your usual start"));
    }
}

// ── the new hub finds no request, and comes up where the old one was ──

#[test]
fn the_request_is_acked_before_the_new_hub_is_started() {
    {
        let f = fixture();
        let ended = f.written_and_ended();
        a_report_waits(&f);
        assert_eq!(f.messages().len(), 2);
        let pass = Pass::at(ended + 10, row("s1", AgentStatus::Done, ended));
        assert_eq!(pass.run(&f), Some(HubNoteStep::Reset));
        assert_eq!(*pass.inbox_at_start.borrow(), ["report"]);
    }
    // And on the start a restarted resident owes.
    let f = fixture();
    f.written_and_ended();
    let request = f.notes().request.unwrap();
    registry::claim_hub_note_stop(
        &f.ctx.state,
        &f.ctx.repo.slug,
        &request.id,
        "s1",
        &request.written_at.unwrap(),
        None,
    )
    .unwrap();
    std::fs::remove_file(f.ctx.state.join("hubs/acme-widget.json")).unwrap();
    assert_eq!(f.messages().len(), 1);
    let pass = Pass {
        old_hub: Liveness::Gone,
        ..Pass::at(now_secs() + 30, row("s1", AgentStatus::Done, now_secs()))
    };
    assert_eq!(pass.run(&f), Some(HubNoteStep::Reset));
    assert!(pass.inbox_at_start.borrow().is_empty());
}

#[test]
fn the_jobs_start_names_the_repository_it_resolved() {
    let mut f = fixture();
    let main = tempfile::tempdir().unwrap();
    f.ctx.repo.main = main.path().to_string_lossy().to_string();
    std::fs::remove_file(f.ctx.state.join("hubs/acme-widget.json")).unwrap();
    let TabOutcome::Opened(done) = start_hub_with(&f.ctx, HubStart::New, true).unwrap() else {
        panic!("no hub is running");
    };
    assert!(!done.ran);
    assert!(done.script.contains("--repo"), "{}", done.script);
    assert!(done.script.contains("acme/widget"), "{}", done.script);
    assert!(done.script.contains("--new"), "{}", done.script);
}

#[test]
fn a_start_does_not_name_the_repository_origin_gives() {
    let mut f = fixture();
    let main = tempfile::tempdir().unwrap();
    f.ctx.repo.main = main.path().to_string_lossy().to_string();
    for args in [
        &["init", "-q"][..],
        &["remote", "add", "origin", "git@github.com:acme/widget.git"],
    ] {
        let mut full = vec!["-C", f.ctx.repo.main.as_str()];
        full.extend_from_slice(args);
        assert!(
            crate::infra::git::git(&full, None)
                .unwrap()
                .status
                .success(),
            "git {args:?}"
        );
    }
    std::fs::remove_file(f.ctx.state.join("hubs/acme-widget.json")).unwrap();
    let TabOutcome::Opened(done) = start_hub_with(&f.ctx, HubStart::New, true).unwrap() else {
        panic!("no hub is running");
    };
    assert!(!done.script.contains("--repo"), "{}", done.script);
}

#[test]
fn a_start_of_the_review_hub_never_names_a_repository() {
    let f = fixture();
    let ctx = registry::review_context(&f.ctx.state).unwrap();
    let TabOutcome::Opened(done) = start_hub_with(&ctx, HubStart::New, true).unwrap() else {
        panic!("no hub is running");
    };
    assert!(!done.script.contains("--repo"), "{}", done.script);
}

#[test]
fn a_printed_command_carries_the_repository_unless_origin_gives_it() {
    let f = fixture();
    let mut repo = f.ctx.repo.clone();
    repo.nwo_source = "origin";
    assert_eq!(hub_note_command_flags(&repo), "");
    for source in ["argument", "dirname"] {
        repo.nwo_source = source;
        let flags = hub_note_command_flags(&repo);
        assert!(flags.starts_with(" --repo "), "{flags}");
        assert!(flags.contains("acme/widget"), "{flags}");
    }
    repo.nwo_source = "origin";
    repo.hub = Some("ALPHA-1".to_string());
    assert!(hub_note_command_flags(&repo).starts_with(" --hub="));
}

// ── an ack that fails ────────────────────────────────────────────

/// A file where the inbox's archive goes: nothing can be filed there.
fn break_the_archive(f: &Fixture) -> PathBuf {
    let archive = f.ctx.state.join("inbox/acme-widget/read");
    std::fs::remove_dir_all(&archive).ok();
    std::fs::write(&archive, "").unwrap();
    archive
}

#[test]
fn a_request_that_cannot_be_acked_leaves_the_hub_running() {
    let f = fixture();
    let ended = f.written_and_ended();
    let archive = break_the_archive(&f);
    let done = row("s1", AgentStatus::Done, ended);
    let pass = Pass::at(ended + 10, done.clone());
    let Some(HubNoteStep::StopFailed(why)) = pass.run(&f) else {
        panic!("the stop is not made");
    };
    assert!(why.contains("acked"), "{why}");
    assert!(pass.untouched());
    let notes = f.notes();
    assert!(notes.request.unwrap().stopping_at.is_none());
    assert!(notes.note.unwrap().stopped_at.is_none());
    let id = f.notes().request.unwrap().id;
    assert_eq!(
        hub_note_messages(&f.ctx.state, &f.ctx.repo.slug, &id).len(),
        1
    );

    std::fs::remove_file(archive).unwrap();
    assert_eq!(Pass::at(ended + 20, done).run(&f), Some(HubNoteStep::Reset));
}

#[test]
fn a_restarted_resident_starts_the_hub_though_the_request_cannot_be_acked() {
    let f = fixture();
    f.written_and_ended();
    let request = f.notes().request.unwrap();
    registry::claim_hub_note_stop(
        &f.ctx.state,
        &f.ctx.repo.slug,
        &request.id,
        "s1",
        &request.written_at.unwrap(),
        None,
    )
    .unwrap();
    std::fs::remove_file(f.ctx.state.join("hubs/acme-widget.json")).unwrap();
    break_the_archive(&f);
    let pass = Pass {
        old_hub: Liveness::Gone,
        ..Pass::at(now_secs() + 30, row("s1", AgentStatus::Done, now_secs()))
    };
    assert!(matches!(
        pass.run(&f),
        Some(HubNoteStep::ResetWithRequestLeft(_))
    ));
    assert_eq!(pass.starts.get(), 1);
    assert!(f.notes().request.is_none());
}

#[test]
fn a_stop_that_fails_after_the_ack_is_asked_again_with_the_message_left_anew() {
    let f = fixture();
    let ended = f.written_and_ended();
    let failing = Pass {
        stop: Err("no pane".to_string()),
        ..Pass::at(ended + 10, row("s1", AgentStatus::Done, ended))
    };
    assert!(matches!(failing.run(&f), Some(HubNoteStep::StopFailed(_))));
    assert!(f.messages().is_empty());
    // The hub goes on to another turn.
    let later = Pass::at(ended + 30, row("s1", AgentStatus::Running, ended + 20));
    assert_eq!(later.run(&f), Some(HubNoteStep::AskedAgain));
    let id = f.notes().request.unwrap().id;
    assert_eq!(
        hub_note_messages(&f.ctx.state, &f.ctx.repo.slug, &id).len(),
        1
    );
}

/// A generic agent's standing rule to wait for what it started does not keep it from ending the
/// turn that wrote the note.
#[test]
fn the_generic_waiting_rules_except_the_hub_note() {
    let text = crate::kernel::prompts::find("adj-hub").unwrap().raw_content;
    let at = text.find("- **Waiting.** Do not count on").unwrap();
    let rule = &text[at..at + text[at..].find("<!-- /agent -->").unwrap()];
    assert!(
        rule.contains("One exception") && rule.contains("end the turn"),
        "{rule}"
    );
    assert!(text.contains("board's hub note: stop it first"));
}

// ── the last look, after the ack ─────────────────────────────────

/// The third read of the row is the one after the claim and the ack.
#[test]
fn a_turn_that_starts_during_the_ack_stops_nothing_and_is_asked_again() {
    let f = fixture();
    let ended = f.written_and_ended();
    let pass = Pass {
        again: Some(Some(row("s1", AgentStatus::Running, ended + 10))),
        again_from: 3,
        ..Pass::at(ended + 10, row("s1", AgentStatus::Done, ended))
    };
    assert_eq!(pass.run(&f), Some(HubNoteStep::AskedAgain));
    assert!(pass.untouched());
    let notes = f.notes();
    let request = notes.request.unwrap();
    assert!(request.stopping_at.is_none() && request.written_at.is_none());
    assert!(notes.note.unwrap().stopped_at.is_none());
    assert_eq!(f.messages().len(), 1, "left anew");
}

#[test]
fn a_row_that_cannot_be_read_after_the_ack_is_tried_again() {
    let f = fixture();
    let ended = f.written_and_ended();
    let done = row("s1", AgentStatus::Done, ended);
    let pass = Pass {
        again: Some(None),
        again_from: 3,
        ..Pass::at(ended + 10, done.clone())
    };
    assert_eq!(pass.run(&f), None);
    assert!(pass.untouched() && f.notes().request.unwrap().stopping_at.is_none());
    assert_eq!(Pass::at(ended + 20, done).run(&f), Some(HubNoteStep::Reset));
}

// ── a note's storage that cannot be written ──────────────────────

/// A directory where the lock goes: the record can be read and not changed, whoever runs this.
fn break_the_lock(f: &Fixture) -> PathBuf {
    let lock = f.ctx.state.join("hub-notes/acme-widget.lock");
    std::fs::remove_file(&lock).ok();
    std::fs::create_dir(&lock).unwrap();
    lock
}

#[test]
fn a_plain_stop_goes_ahead_when_the_request_cannot_be_ended_but_not_over_a_claim() {
    // One fixture at a time: each holds the process-wide sandbox lock.
    {
        let f = fixture();
        f.ask();
        break_the_lock(&f);
        withdraw_hub_note_before(&f.ctx).unwrap();
        assert!(f.notes().request.is_some(), "it could not be ended");
        assert!(f.messages().is_empty(), "the next hub is not to act on it");
    }
    let f = fixture();
    f.written_and_ended();
    let request = f.notes().request.unwrap();
    registry::claim_hub_note_stop(
        &f.ctx.state,
        &f.ctx.repo.slug,
        &request.id,
        "s1",
        &request.written_at.unwrap(),
        None,
    )
    .unwrap();
    break_the_lock(&f);
    assert!(withdraw_hub_note_before(&f.ctx).is_err());
    assert_eq!(f.messages().len(), 1);
}

// ── a message that could not be left ─────────────────────────────

#[test]
fn a_message_that_could_not_be_left_again_is_left_before_the_next_wake() {
    let f = fixture();
    let ended = f.written_and_ended();
    // The hub acked the request itself and went on, and the inbox cannot take another.
    let name = f.messages()[0].name.clone();
    mail::ack(&f.ctx.state, &f.ctx.repo.slug, &name).unwrap();
    let inbox = f.ctx.state.join("inbox/acme-widget");
    let aside = f.ctx.state.join("inbox-aside");
    std::fs::rename(&inbox, &aside).unwrap();
    std::fs::write(&inbox, "").unwrap();
    let later = Pass::at(ended + 30, row("s1", AgentStatus::Running, ended + 20));
    assert!(matches!(later.run(&f), Some(HubNoteStep::Failed(_))));
    assert!(f.notes().request.unwrap().written_at.is_none());
    std::fs::remove_file(&inbox).unwrap();
    std::fs::rename(&aside, &inbox).unwrap();

    // Not while a turn runs, in which the hub may have acked it just now.
    let busy = Pass::at(ended + 40, row("s1", AgentStatus::Running, ended + 20));
    assert_eq!(busy.run(&f), None);
    assert!(f.messages().is_empty() && busy.wakes.get() == 0);

    let idle = Pass::at(ended + 50, row("s1", AgentStatus::Done, ended + 45));
    assert_eq!(idle.run(&f), Some(HubNoteStep::Woken));
    let id = f.notes().request.unwrap().id;
    assert_eq!(
        hub_note_messages(&f.ctx.state, &f.ctx.repo.slug, &id).len(),
        1
    );
}
