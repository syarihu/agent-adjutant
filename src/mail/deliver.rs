use super::*;
use crate::infra::notify;
use crate::infra::terminal::{self, Wake};
use crate::kernel::agents::{Role, configured_runner, without_choice};
use crate::kernel::config::Settings;

/// What a message came to, given whether anyone was there to read it, whether it called for a
/// wake, and what the wake came to when one was tried: whether the session was woken, and,
/// when the screen is what stopped it, the reason. Any other failure is left unsaid, as it
/// always was.
///
/// The wake is run only when someone is there and it is called for.
pub(crate) fn reached_after(
    present: bool,
    wake_needed: bool,
    wake: impl FnOnce() -> Option<Result<terminal::Performed, String>>,
) -> Reached {
    if !present {
        return Reached::NotRunning;
    }
    if !wake_needed {
        return Reached::Running {
            wake: NotWoken::NotNeeded,
        };
    }
    match wake() {
        Some(Ok(done)) if done.ran => Reached::Woken,
        Some(Ok(done)) if done.screen => Reached::Running {
            wake: NotWoken::Held {
                why: Some(done.description),
            },
        },
        _ => Reached::Running {
            wake: NotWoken::Held { why: None },
        },
    }
}

/// Keep the screen a wake gave up on without recognising it, in `wake-screens/<pid>.txt` under
/// the state dir, and say where in the description. It is the only way to see afterwards how
/// a screen the reader does not know is drawn. The file is private, since the screen can hold
/// anything the agent printed, and its text is left out of the description for the same
/// reason. A wake that could not keep it is reported as it was: this is a trace, not a part of
/// the wake.
pub(crate) fn keep_seen_screen(
    state: &Path,
    pid: u32,
    mut done: terminal::Performed,
) -> terminal::Performed {
    let Some(seen) = done.seen.take() else {
        return done;
    };
    let plain: String = seen.lines().map(|l| strip_escapes(l) + "\n").collect();
    let path = state.join("wake-screens").join(format!("{pid}.txt"));
    if crate::infra::fs::write_text_private(&path, &plain).is_ok() {
        done.description = format!(
            "{} (the screen it saw is kept in {})",
            done.description,
            path.display()
        );
    }
    done
}

/// What a wake in one direction is made with: the hook and the built-in line.
fn wake_settings(settings: &Settings, to_hub: bool) -> (&Wake, &'static str) {
    match to_hub {
        true => (&settings.hub_wake, terminal::HUB_WAKE_LINE),
        false => (&settings.worker_wake, terminal::WORKER_WAKE_LINE),
    }
}

/// The program whose screen a wake reads. `session` is the program of the session being woken,
/// which the config stands in for only when the session says none: it may run another agent
/// than the config names now. A running session that says none was started before programs were
/// recorded, so what is chosen through `roles` is not it.
fn wake_runner(settings: &Settings, to_hub: bool, session: Option<String>) -> Option<String> {
    let role = match to_hub {
        true => Role::Hub,
        false => Role::Worker,
    };
    session.or_else(|| configured_runner(&without_choice(settings), role))
}

/// Whether the built-in wake will read the screen of a receiver that says nothing of itself.
#[cfg(test)]
pub fn wake_looks_at_screen(settings: &Settings, to_hub: bool) -> bool {
    looks_at_screen(settings, to_hub, None)
}

/// Whether the built-in wake will read the receiver's screen before typing, for the hub or for
/// the worker in `worktree`.
pub fn wake_looks_at_screen_for(ctx: &Context, worktree: &Path, to_hub: bool) -> bool {
    let table = ProcessTable::each();
    let session = match to_hub {
        true => hub_program(&ctx.state, &table, &ctx.repo.slug, &ctx.repo.hub_name),
        false => worker_program(&ctx.state, &table, worktree),
    };
    looks_at_screen(&ctx.settings, to_hub, session)
}

fn looks_at_screen(settings: &Settings, to_hub: bool, session: Option<String>) -> bool {
    let (wake, _) = wake_settings(settings, to_hub);
    let runner = wake_runner(settings, to_hub, session);
    !wake.hook.is_off()
        && wake.hook.template().is_none()
        && settings.terminal.is_tmux()
        && look_before_typing(wake_agent(runner.as_deref())).is_some()
}

/// Leave a message for the hub, poke its tab if needed, and tell the person.
///
/// Shared by `adj send` and by the dashboard's hand-over, which is the whole reason it is a
/// function: the three steps are one rule, and a second copy of it is a second set of
/// conditions about when to wake and when to notify — drifting from the day it is written.
pub fn deliver_to_hub(ctx: &Context, message: &Message) -> Result<DeliveryOutcome, String> {
    deliver_to_hub_with_wake(ctx, message, true, None)
}

/// `deliver_to_hub`, choosing whether to tell the person. Not when they are the sender: a
/// decision made on the board a moment ago does not need a banner to say it was made.
pub fn deliver_to_hub_announcing(
    ctx: &Context,
    message: &Message,
    announce: bool,
) -> Result<DeliveryOutcome, String> {
    deliver_to_hub_with_wake(ctx, message, announce, None)
}

/// `deliver_to_hub`, choosing whether to announce and optionally overriding the wake decision.
pub fn deliver_to_hub_with_wake(
    ctx: &Context,
    message: &Message,
    announce: bool,
    wake: Option<bool>,
) -> Result<DeliveryOutcome, String> {
    Ok(post_to_hub_with_wake(ctx, message, wake)?.follow_up(ctx, announce))
}

/// Hold the wake while the session's row says its agent is busy, whatever the terminal: the
/// screen is read for tmux alone, and a row is the one thing that says it for iTerm2 or a
/// generic runner. A wake that is turned off is left to answer for itself.
fn hold_for_row(
    wake: &Wake,
    pid: u32,
    read: impl Fn() -> Option<AgentSession>,
) -> Result<(), terminal::Performed> {
    if wake.hook.is_off() {
        return Ok(());
    }
    hold::wait_for_row(read, std::thread::sleep, now_secs, pid)
}

/// Why nothing is typed into the hub, or `None` when the wake may go: its hub note, then what
/// its row says (`wait_for_row`), then the note again, which can have been written while the
/// row was waited on.
fn hold_wake_to_hub(
    ctx: &Context,
    wake: &Wake,
    pid: u32,
    wait_for_row: impl FnOnce() -> Result<(), terminal::Performed>,
) -> Option<terminal::Performed> {
    hold_for_hub_note(ctx, wake, pid)
        .or_else(|| wait_for_row().err())
        .or_else(|| hold_for_hub_note(ctx, wake, pid))
}

/// Hold the wake to a hub that has written its note and is about to be stopped: what was typed
/// into it now would start a turn after the note. The message stays in the inbox for the next
/// hub.
fn hold_for_hub_note(ctx: &Context, wake: &Wake, pid: u32) -> Option<terminal::Performed> {
    let held = !wake.hook.is_off()
        && hub_note_holds_wake(&ctx.state, &ctx.repo.slug, now_secs(), &|| {
            hub_agent_session(&ctx.state, &ProcessTable::each(), &ctx.repo.slug)
                .map(|row| row.session_id)
        });
    held.then(|| terminal::Performed {
        description: format!(
            "the wake was not typed into the session (pid {pid}): the hub has written its hub \
             note and is about to be reset"
        ),
        script: String::new(),
        ran: false,
        screen: true,
        seen: None,
    })
}

/// Whether the wake to a hub or to the worker in `worktree` will look at the session's row
/// before typing, because the session has one.
pub fn wake_holds_for_session(ctx: &Context, worktree: &Path, to_hub: bool) -> bool {
    let (wake, _) = wake_settings(&ctx.settings, to_hub);
    !wake.hook.is_off()
        && if to_hub {
            hub_agent_session(&ctx.state, &ProcessTable::each(), &ctx.repo.slug)
        } else {
            worker_agent_session(&ctx.state, &ProcessTable::each(), worktree)
        }
        .is_some()
}

/// Poke the hub's tab with the wake line, without leaving a message for it. `None` when the hub
/// is not running; otherwise what the wake came to, which for a running hub with no process to
/// find a tab by is an error saying so.
///
/// The one copy of the wake rule: a delivery follows up with it, and so does the board's button
/// that wakes a hub with messages waiting.
pub fn wake_hub(ctx: &Context, subject: &str) -> Option<Result<terminal::Performed, String>> {
    let hub = hub_status(&ctx.state, &ctx.repo.slug, &ctx.repo.hub_name);
    if !hub.present {
        return None;
    }
    let (wake, default_line) = wake_settings(&ctx.settings, true);
    Some(match hub.pid {
        Some(pid) => {
            if let Some(held) = hold_wake_to_hub(ctx, wake, pid, || {
                hold_for_row(wake, pid, || {
                    hub_agent_session(&ctx.state, &ProcessTable::each(), &ctx.repo.slug)
                })
            }) {
                return Some(Ok(held));
            }
            let session = hub_program(
                &ctx.state,
                &ProcessTable::each(),
                &ctx.repo.slug,
                &ctx.repo.hub_name,
            );
            let runner = wake_runner(&ctx.settings, true, session);
            terminal::wake(
                &ctx.settings.terminal,
                hub.terminal.as_ref(),
                wake,
                pid,
                subject,
                default_line,
                look_before_typing(wake_agent(runner.as_deref())),
                false,
            )
            .map(|done| keep_seen_screen(&ctx.state, pid, done))
        }
        None => Err("the hub has no process to find its tab by".to_string()),
    })
}

/// A message written into the hub's inbox, its two follow-ups not yet run.
pub struct Posted {
    subject: String,
    delivery: Delivery,
    wake_needed: bool,
}

/// The first half of `deliver_to_hub`: the message is in the inbox once this returns.
///
/// Split off for a caller holding a lock: writing a file is quick, while waking the hub and
/// notifying run commands of the person's choosing, which can hang. Such a caller posts under
/// the lock and follows up after letting it go.
pub fn post_to_hub(ctx: &Context, message: &Message) -> Result<Posted, String> {
    post_to_hub_with_wake(ctx, message, None)
}

pub fn post_to_hub_with_wake(
    ctx: &Context,
    message: &Message,
    wake: Option<bool>,
) -> Result<Posted, String> {
    let delivery = send(&ctx.state, &ctx.repo.slug, &ctx.repo.hub_name, message)?;
    Ok(posted(ctx, message, delivery, wake))
}

/// `post_to_hub_with_wake`, with headers of the sender's own (`send_tagged`).
pub fn post_to_hub_tagged(
    ctx: &Context,
    message: &Message,
    tags: &[(&str, &str)],
    wake: Option<bool>,
) -> Result<Posted, String> {
    let delivery = send_tagged(
        &ctx.state,
        &ctx.repo.slug,
        &ctx.repo.hub_name,
        message,
        tags,
    )?;
    Ok(posted(ctx, message, delivery, wake))
}

fn posted(ctx: &Context, message: &Message, delivery: Delivery, wake: Option<bool>) -> Posted {
    let subject = header_value(&render_message(message), "subject").unwrap_or_default();
    let wake_needed = wake.unwrap_or_else(|| {
        should_wake_hub(&message.from, &ctx.repo.hub_name, &message.kind, &subject)
    });
    Posted {
        subject,
        delivery,
        wake_needed,
    }
}

impl Posted {
    /// The second half: poke the hub if it is there and waking is needed, and tell the person when `announce`.
    pub fn follow_up(self, ctx: &Context, announce: bool) -> DeliveryOutcome {
        let Posted {
            subject,
            delivery,
            wake_needed,
        } = self;

        let reached = reached_after(delivery.present, wake_needed, || wake_hub(ctx, &subject));

        if announce && wake_needed {
            announce_to_person(ctx, &subject);
        }
        DeliveryOutcome {
            path: delivery.path,
            reached,
        }
    }
}

/// Append to a worktree's outbox, poke the worker sitting in it if waking is needed,
/// and tell the person when poking was not possible.
///
/// Shared by `adj tell` and by a gate's answer, which is the point: both are the hub-to-
/// worker direction, and the rule about when to wake and when to notify is one rule. A
/// worker that was woken reads the message itself, so the notification is what happens
/// *instead* — unlike the other direction, where the hub is unattended and the person is
/// told either way.
pub fn deliver_to_worker(
    ctx: &Context,
    worktree: &std::path::Path,
    from: &str,
    subject: &str,
    body: &str,
    wake: Option<bool>,
) -> Result<DeliveryOutcome, String> {
    let path = tell(worktree, from, subject, body)?;
    Ok(follow_up_tell(ctx, worktree, subject, wake, path))
}

/// The second half of a tell, once the entry is in the outbox at `path`: wake the worker if the
/// subject, or `wake`, calls for it.
pub(super) fn follow_up_tell(
    ctx: &Context,
    worktree: &std::path::Path,
    subject: &str,
    wake: Option<bool>,
    path: PathBuf,
) -> DeliveryOutcome {
    let wake_needed = wake.unwrap_or_else(|| should_wake_worker(subject));
    let reached = wake_worker(ctx, worktree, subject, wake_needed, true);
    DeliveryOutcome { path, reached }
}

/// Poke the worker sitting in a worktree with the wake line, without leaving a message for it,
/// and tell the person when poking was not possible, if `announce`. `wake_needed` is whether the
/// subject calls for a wake; when it does not, nothing is typed and the worker is only looked up.
/// A caller that tries again on its own clock passes `announce: false`, so a wake that keeps
/// being held back is not announced on every try.
///
/// The one copy of the wake rule for a worker: a delivery follows up with it, and so does a
/// request that asks the worker again without leaving its message in the outbox twice.
pub fn wake_worker(
    ctx: &Context,
    worktree: &std::path::Path,
    subject: &str,
    wake_needed: bool,
    announce: bool,
) -> Reached {
    let status = worker_status(worktree);
    let (wake, default_line) = wake_settings(&ctx.settings, false);
    let reached = reached_after(status.present, wake_needed, || {
        status.pid.map(|pid| {
            match hold_for_row(wake, pid, || {
                worker_agent_session(&ctx.state, &ProcessTable::each(), worktree)
            }) {
                Err(held) => Ok(held),
                Ok(()) => {
                    let session = worker_program(&ctx.state, &ProcessTable::each(), worktree);
                    let runner = wake_runner(&ctx.settings, false, session);
                    terminal::wake(
                        &ctx.settings.terminal,
                        status.terminal.as_ref(),
                        wake,
                        pid,
                        subject,
                        default_line,
                        look_before_typing(wake_agent(runner.as_deref())),
                        false,
                    )
                    .map(|done| keep_seen_screen(&ctx.state, pid, done))
                }
            }
        })
    });
    if announce && wake_needed && !matches!(reached, Reached::Woken) {
        announce_to_person(ctx, subject);
    }
    reached
}

/// Tell the person `message` about this repository: through the desktop app or a board page
/// when one is open and `notification` is unset, else as `notification` says. A failure to
/// notify never fails the delivery it announces.
fn announce_to_person(ctx: &Context, message: &str) {
    let _ = crate::registry::notify_person(
        &ctx.state,
        &ctx.settings.notification,
        &ctx.repo.nwo,
        &notify::repo_title(&ctx.repo.repo),
        message,
    );
}

#[cfg(test)]
mod hub_note_hold_tests {
    use super::*;
    use crate::registry;

    /// The delivery starts, and the hub saves its note while the row is waited on.
    #[test]
    fn a_note_written_while_the_row_is_waited_on_holds_the_wake() {
        let sandbox = crate::testing::Sandbox::new(r#"{"repos": {}}"#);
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
        let (wake, _) = wake_settings(&ctx.settings, true);
        let pid = std::process::id();
        // A record and a row, so that the session asked is the one running.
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
        let event = registry::AgentEvent {
            agent: "claude".to_string(),
            session_id: "s1".to_string(),
            hook: registry::HookEvent::SessionStart,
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
        registry::record_agent_event_with(&ctx.state, &event, &ProcessTable::snapshot()).unwrap();
        registry::save_hub_session(
            &ctx.state,
            &ctx.repo.slug,
            &ctx.repo.nwo,
            None,
            &ctx.repo.hub_name,
            "s1",
            None,
        )
        .unwrap();
        registry::begin_hub_note_request(
            &ctx.state,
            &ctx.repo.slug,
            registry::NoteRequest {
                id: "r1".to_string(),
                requested_at: utc_stamp(now_secs()),
                session_id: "s1".to_string(),
                ..registry::NoteRequest::default()
            },
        )
        .unwrap();
        assert!(hold_wake_to_hub(&ctx, wake, pid, || Ok(())).is_none());

        let held = hold_wake_to_hub(&ctx, wake, pid, || {
            registry::write_hub_note(
                &ctx.state,
                &ctx.repo.slug,
                registry::HubNoteInput {
                    next: Some("x".to_string()),
                    ..registry::HubNoteInput::default()
                },
                Some("s1"),
                Some("r1"),
            )
            .unwrap();
            Ok(())
        })
        .expect("held");
        assert!(
            held.description.contains("hub note"),
            "{}",
            held.description
        );
    }
}
