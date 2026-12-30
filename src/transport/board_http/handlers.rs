//! The two things the board can change, and the requests that change them.

use std::path::Path;

use serde_json::{Value, json};

use std::io::Write;

use super::resident::{read_mode_of, refusal_status};
use super::routes::HubAction;
use super::sessions::{input_of, text};
use crate::board::hub::{
    HubAgentMove, MovedHub, Reopened, ask_hub_note, close, find, move_agent, reset, restart, start,
    start_for_key, stop, take_back_hub_note,
};
use crate::board::jobs::ReadNow;
use crate::board::review::HandRefused;
use crate::board::view::{TaskDiffError, task_diff_summary, task_file_diff};
use crate::board::{Server, settings_now};
use crate::infra::http;
use crate::jules::{findings as jules_findings, relay as jules_relay};
use crate::lifecycle::hub::{HubStart, TabOutcome};
use crate::lifecycle::review::TaskAskError;
use crate::mail::MissingWhy;
use crate::others::Requested;

// ── the two things the board can change ──────────────────────────────

pub(super) fn create_task(server: &Server, body: &[u8]) -> Result<Value, String> {
    let input: Value = serde_json::from_slice(body).map_err(|e| format!("bad JSON: {e}"))?;
    // An instruction to `create`, not a field of the task.
    let hand_over = input
        .get("handOver")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let new = crate::task::NewTask::from_json(&input)?;
    // A named agent is checked against the config as it is now, not as the server started.
    let fresh = match new.agent {
        Some(_) => Some(crate::registry::context_at(
            server.ctx.repo.clone(),
            server.ctx.state.clone(),
        )?),
        None => None,
    };
    let created = crate::task::create(fresh.as_ref().unwrap_or(&server.ctx), new, hand_over)?;
    let warnings = crate::transport::wording::create_warnings_json(&created.warnings);
    Ok(json!({
        "task": created.task,
        "handed": created.handed.as_ref().map(crate::mail::Handed::from),
        "warnings": warnings,
    }))
}

pub(super) fn update_task(server: &Server, id: &str, body: &[u8]) -> Result<Value, String> {
    let input: Value = serde_json::from_slice(body).map_err(|e| format!("bad JSON: {e}"))?;
    // An instruction to `update`, not a field of the task.
    let hand_over = input
        .get("handOver")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let patch = crate::task::TaskPatch::from_json(&input)?;
    let updated = crate::task::update(&server.ctx, id, &patch, hand_over)?;
    let warnings = crate::transport::wording::update_warnings_json(&updated.warnings);
    Ok(json!({
        "task": updated.task,
        "handed": updated.handed.as_ref().map(crate::mail::Handed::from),
        "warnings": warnings,
    }))
}

/// `GET /api/tasks/<id>/diff` (optional `?path=<rel>&scope=<all|committed|uncommitted|untracked>`).
pub(super) fn serve_task_diff(
    server: &Server,
    id: &str,
    req: &http::Request,
    out: &mut impl Write,
) -> std::io::Result<()> {
    let reply_err = |out: &mut _, err: TaskDiffError| {
        let (status, msg) = match err {
            TaskDiffError::NotFound(m) => (404, m),
            TaskDiffError::BadRequest(m) => (400, m),
            TaskDiffError::Failed(m) => (500, m),
        };
        http::json(out, status, &json!({ "error": msg }).to_string())
    };
    if let Some(path) = req.param("path") {
        let scope = req.param("scope").unwrap_or("all");
        let scope = match scope {
            "all" | "committed" | "uncommitted" | "untracked" => scope,
            _ => {
                return http::json(out, 400, &json!({ "error": "invalid scope" }).to_string());
            }
        };
        return match task_file_diff(server, id, path, scope) {
            Ok(diff) => match serde_json::to_string(&diff) {
                Ok(body) => http::json(out, 200, &body),
                Err(e) => http::json(out, 500, &json!({ "error": e.to_string() }).to_string()),
            },
            Err(e) => reply_err(out, e),
        };
    }
    match task_diff_summary(server, id) {
        Ok(summary) => match serde_json::to_string(&summary) {
            Ok(body) => http::json(out, 200, &body),
            Err(e) => http::json(out, 500, &json!({ "error": e.to_string() }).to_string()),
        },
        Err(e) => reply_err(out, e),
    }
}

/// `POST /api/tasks/<id>/ai`: queue a read-through of the task's PR (or, with `mode` split, a split
/// proposal) as a request for one is, and start the readers next in line. Writes its own status:
/// a task that is not there is 404, one with no PR yet 409 `no-pr`, a PR this cannot read 400, and
/// a refusal the code-review hub or the record gives is what `POST /api/others/ai` answers for it.
pub(super) fn ask_for_task_read(
    server: &Server,
    id: &str,
    body: &[u8],
    out: &mut impl Write,
) -> std::io::Result<()> {
    // An empty body is no options; anything else must be a JSON object. Refused before anything is
    // read or written.
    let input: Value = if body.iter().all(u8::is_ascii_whitespace) {
        json!({})
    } else {
        match serde_json::from_slice::<Value>(body) {
            Ok(input) if input.is_object() => input,
            Ok(_) => {
                return http::json(
                    out,
                    400,
                    &json!({ "error": "bad JSON: expected an object" }).to_string(),
                );
            }
            Err(e) => {
                return http::json(
                    out,
                    400,
                    &json!({ "error": format!("bad JSON: {e}") }).to_string(),
                );
            }
        }
    };
    let mode = match read_mode_of(&input) {
        Ok(mode) => mode,
        Err(why) => return http::json(out, 400, &json!({ "error": why }).to_string()),
    };
    match crate::board::review::ask_for_task(&server.ctx, id, mode) {
        Ok(asked) => {
            let (Requested::Queued(record) | Requested::Already(record)) = asked.requested;
            // `warning` is set when the queue could not be worked after the request was taken.
            http::json(
                out,
                200,
                &json!({ "record": record, "warning": asked.queue_error.as_deref().map(crate::transport::wording::queue_warning) }).to_string(),
            )
        }
        Err(why) => {
            let (status, because) = match &why {
                TaskAskError::NoTask => (404, None),
                TaskAskError::TaskUnreadable(_) => (500, None),
                TaskAskError::Syncing => (409, Some("syncing")),
                TaskAskError::PrChanged => (409, Some("pr-changed")),
                TaskAskError::NoPr => (409, Some("no-pr")),
                TaskAskError::NotReadable(_) => (400, None),
                TaskAskError::Refused(refused) => refusal_status(refused),
            };
            http::json(
                out,
                status,
                &json!({ "error": crate::transport::wording::task_review_refusal(&why), "why": because })
                    .to_string(),
            )
        }
    }
}

/// `POST /api/tasks/<id>/hand`: hand the drafts of the task's PR to its worker. The body is
/// `{"pr": "owner/repo#N"}`, the PR the page showed them for. Writes its own status: a body that is
/// not that is 400, a task that is not there 404, a refusal that is about the state of the task, its
/// PR or its gates 409 with `why`, and what could not be read or written 500.
pub(super) fn hand_to_worker(
    server: &Server,
    id: &str,
    body: &[u8],
    out: &mut impl Write,
) -> std::io::Result<()> {
    let pr = match serde_json::from_slice::<Value>(body) {
        Ok(input) if input.is_object() => match input.get("pr").and_then(Value::as_str) {
            Some(pr) if !pr.trim().is_empty() => pr.to_string(),
            _ => {
                return http::json(
                    out,
                    400,
                    &json!({ "error": "the PR the drafts are of is required" }).to_string(),
                );
            }
        },
        Ok(_) => {
            return http::json(
                out,
                400,
                &json!({ "error": "bad JSON: expected an object" }).to_string(),
            );
        }
        Err(e) => {
            return http::json(
                out,
                400,
                &json!({ "error": format!("bad JSON: {e}") }).to_string(),
            );
        }
    };
    match crate::board::review::hand_to_worker(&server.ctx, id, &pr) {
        Ok(done) => http::json(
            out,
            200,
            &json!({
                "gate": { "id": done.gate_id, "kind": done.kind, "shelf": done.shelf },
                "sent": done.sent,
                "overall": done.overall,
                "at": done.at,
                "present": done.present,
                "woken": done.woken,
            })
            .to_string(),
        ),
        Err(why) => {
            let (status, because) = hand_status(&why);
            http::json(
                out,
                status,
                &json!({ "error": crate::transport::wording::hand_refusal(&why), "why": because })
                    .to_string(),
            )
        }
    }
}

/// The status a refusal to hand the drafts over is answered with, and the `why` the page words it by.
pub(super) fn hand_status(why: &HandRefused) -> (u16, Option<&'static str>) {
    match why {
        HandRefused::NoTask => (404, None),
        HandRefused::Nothing => (400, None),
        HandRefused::NoPr => (409, Some("no-pr")),
        HandRefused::PrChanged => (409, Some("pr-changed")),
        HandRefused::PrDone => (409, Some("pr-done")),
        HandRefused::NoRecord => (409, Some("no-record")),
        HandRefused::NoWorker => (409, Some("no-worker")),
        HandRefused::NoGate => (409, Some("no-gate")),
        HandRefused::GateWaiting(_) => (409, Some("gate-waiting")),
        HandRefused::GateChanged => (409, Some("gate-changed")),
        HandRefused::Busy => (409, Some("busy")),
        HandRefused::Unreadable(_) | HandRefused::Failed(_) => (500, None),
    }
}

/// The three buttons a card has for the worker behind it: raise its tab, open its worktree in
/// the editor, close its tab. All through the same templates the commands use.
///
/// Only a worktree of this checkout is acted on. The path comes from the page, and these run
/// commands — `ide` a template of the person's own choosing — so a path the board did not
/// list is refused rather than handed on.
pub(super) fn act_on_worktree(server: &Server, action: &str, body: &[u8]) -> Result<Value, String> {
    let input: Value = serde_json::from_slice(body).map_err(|e| format!("bad JSON: {e}"))?;
    let worktree = input
        .get("worktree")
        .and_then(Value::as_str)
        .ok_or("a worktree is required")?;
    let known = crate::kernel::identity::linked_worktrees(&server.ctx.repo.main)?;
    if !known.iter().any(|w| w == worktree) {
        return Err(format!("not a worktree of this repository: {worktree}"));
    }
    let path = Path::new(worktree);
    let settings = settings_now(server);
    match action {
        "focus" => {
            let done = crate::lifecycle::worker::focus_worker(&settings, path, false)?;
            Ok(json!({
                "present": done.is_some(),
                "ran": done.as_ref().is_some_and(|d| d.ran),
            }))
        }
        "ide" => {
            let command = crate::infra::ide::open_command(settings.ide.as_deref(), worktree)
                .ok_or(crate::transport::wording::IDE_NOT_SET)?;
            crate::infra::shell::run_shell(&command)?;
            Ok(json!({ "ran": true }))
        }
        "close" => {
            let closed = crate::lifecycle::worker::close(&settings, path, false)?.is_free();
            Ok(json!({ "closed": closed }))
        }
        other => Err(format!("no such action: {other}")),
    }
}

/// Poke this board's hub to read what is waiting for it, without leaving it a message: the
/// button on the agent board's hub entry. The wake is what `deliver_to_hub` runs, with the
/// settings as they are now; `woken` is whether it typed, and `why` is what stopped it when
/// the screen did. A refused wake is an answer, not an error.
pub(super) fn wake_hub(server: &Server) -> Result<Value, String> {
    let ctx = crate::registry::Context {
        settings: settings_now(server),
        ..server.ctx.clone()
    };
    // The oldest message still to be read names the wake, as the delivery of it would have.
    let subject = crate::mail::pending(&ctx.state, &ctx.repo.slug)
        .messages
        .into_iter()
        .find(|m| {
            !m.seen
                && crate::mail::should_wake_hub(&m.from, &ctx.repo.hub_name, &m.kind, &m.subject)
        })
        .map(|m| m.subject)
        .unwrap_or_default();
    Ok(match crate::mail::wake_hub(&ctx, &subject) {
        None => json!({ "present": false, "woken": false, "screen": false }),
        Some(Ok(done)) if done.ran => json!({ "present": true, "woken": true, "screen": false }),
        Some(Ok(done)) => json!({
            "present": true,
            "woken": false,
            "screen": done.screen,
            "why": done.description,
        }),
        Some(Err(why)) => json!({ "present": true, "woken": false, "screen": false, "why": why }),
    })
}

/// Raise the hub's tab: 「タブで話す」 on a gate the hub opened, which sits in the main
/// checkout where there is no worker to raise.
pub(super) fn focus_hub(server: &Server) -> Result<Value, String> {
    let ctx = crate::registry::Context {
        settings: settings_now(server),
        ..server.ctx.clone()
    };
    let raised = crate::lifecycle::hub::focus(&ctx, false)?;
    Ok(json!({
        "present": raised.is_some(),
        "ran": raised.as_ref().is_some_and(|r| r.done.ran),
    }))
}

/// Read this board's parent issue now: the button beside a parent-task hub's title. It reads only
/// that one issue, keeps its title and sub-issue counts, and answers with them. Another read of
/// it being out (`busy`) and an issue that is not there (`missing`) are answers; a read that
/// failed is the error, whose text is what GitHub or `gh` said.
pub(super) fn read_hub_title(server: &Server) -> Result<Value, String> {
    let ctx = &server.ctx;
    let Some(key) = ctx.repo.hub.as_deref() else {
        return Err("this board's hub is not a parent-task hub".to_string());
    };
    Ok(
        match server.hub_titles.read_now(ctx, &ctx.repo.slug, key)? {
            ReadNow::Read {
                title,
                total,
                completed,
                read_at,
            } => json!({
                "title": title,
                "total": total,
                "completed": completed,
                "readAt": read_at,
            }),
            ReadNow::Busy => json!({ "busy": true }),
            ReadNow::NotFound => json!({ "missing": MissingWhy::NotFound }),
            ReadNow::Missing(why) => json!({ "missing": why }),
        },
    )
}

/// Start, stop, close, reset or restart one of the repository's hubs from the board, or ask it to
/// hand over (and take that back). `id` is the
/// `hubs[].id` the page was given, so the page can only name a hub this repository was found to
/// have.
pub(super) fn act_on_hub(
    server: &Server,
    id: &str,
    action: HubAction,
    body: &[u8],
) -> Result<Value, String> {
    let input: Value = match body.is_empty() {
        true => json!({}),
        false => serde_json::from_slice(body).map_err(|e| format!("bad JSON: {e}"))?,
    };
    // A move that names no agent is refused before anything is looked up.
    let move_to = match action {
        HubAction::MoveAgent => Some(move_request(&input)?),
        _ => None,
    };
    let hub = find(server, id)?;
    match action {
        HubAction::Start => {
            let how = hub_start_of(&input)?;
            Ok(match start(server, &hub, how)? {
                TabOutcome::Opened(done) => {
                    json!({ "started": true, "description": done.description })
                }
                TabOutcome::AlreadyRunning(status) => {
                    json!({ "alreadyRunning": true, "pid": status.pid })
                }
            })
        }
        HubAction::Reset => Ok(reopened("reset", reset(server, &hub)?)),
        HubAction::Restart => Ok(reopened("restarted", restart(server, &hub)?)),
        HubAction::HandOver => {
            let asked = ask_hub_note(server, &hub, None)?;
            Ok(json!({ "requested": true, "woken": asked.woken, "why": asked.why }))
        }
        HubAction::MoveAgent => {
            let asked = move_to.ok_or("an agent is required")?;
            Ok(
                match move_agent(server, &hub, &asked.agent, asked.save, asked.stopped)? {
                    HubAgentMove::Asked(asked) => {
                        json!({ "requested": true, "woken": asked.woken, "why": asked.why })
                    }
                    HubAgentMove::Moved(done) => moved_hub(done),
                },
            )
        }
        HubAction::HandOverCancel => {
            take_back_hub_note(server, &hub)?;
            Ok(json!({ "cancelled": true }))
        }
        HubAction::Stop => {
            let was_running = stop(server, &hub)?;
            Ok(json!({ "stopped": true, "wasRunning": was_running }))
        }
        HubAction::Close => {
            let closed = close(server, &hub)?;
            let mut reply = json!({ "closed": true, "wasRunning": closed.was_running, "unread": closed.unread });
            if !closed.warnings.is_empty() {
                reply["warnings"] = json!(closed.warnings);
            }
            Ok(reply)
        }
    }
}

/// What a `move-agent` request names.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct MoveAsked {
    pub agent: String,
    pub save: bool,
    /// The page showed the hub stopped.
    pub stopped: bool,
}

/// Read a `move-agent` request. `save` is true when left out: the move that loses nothing.
pub(super) fn move_request(input: &Value) -> Result<MoveAsked, String> {
    let agent = text(input, "agent")?.ok_or("an agent is required")?;
    let flag = |key: &str, unsaid: bool| match input.get(key) {
        None | Some(Value::Null) => Ok(unsaid),
        Some(Value::Bool(said)) => Ok(*said),
        Some(_) => Err(format!("{key} has to be true or false")),
    };
    Ok(MoveAsked {
        agent: agent.to_string(),
        save: flag("save", true)?,
        stopped: flag("stopped", false)?,
    })
}

/// A move's answer. `moved` is false when another start came first with another agent.
pub(super) fn moved_hub(done: MovedHub) -> Value {
    let mut reply = match done.outcome {
        TabOutcome::Opened(opened) => json!({
            "started": true,
            "description": opened.description,
        }),
        TabOutcome::AlreadyRunning(status) => json!({
            "alreadyRunning": true,
            "pid": status.pid,
        }),
    };
    reply["moved"] = json!(done.on_agent);
    reply["wasRunning"] = json!(done.was_running);
    if let Some(warning) = done.warning {
        reply["warning"] = json!(warning);
    }
    reply
}

/// A reset's or a restart's answer, `word` saying which. When a hub is up that this request
/// did not start (nothing was running, or another start won the race after the stop), it is
/// not the conversation that was asked for, and the answer must not say it is.
fn reopened(word: &str, done: Reopened) -> Value {
    match done.outcome {
        TabOutcome::Opened(opened) => json!({
            word: true,
            "wasRunning": done.was_running,
            "started": true,
            "description": opened.description,
        }),
        TabOutcome::AlreadyRunning(status) => json!({
            word: false,
            "wasRunning": done.was_running,
            "alreadyRunning": true,
            "pid": status.pid,
        }),
    }
}

/// Start the hub for the parent-task key a request names (`POST /api/hubs`), and say where it
/// is listed.
pub(super) fn start_parent_hub(server: &Server, body: &[u8]) -> Result<Value, String> {
    let input = input_of(body)?;
    let key = text(&input, "key")?.ok_or("a key is required")?;
    let how = hub_start_of(&input)?;
    let (at, outcome) = start_for_key(server, key, how)?;
    let hub = json!({ "id": at.id, "slug": at.slug });
    Ok(match outcome {
        TabOutcome::Opened(done) => json!({
            "started": true,
            "description": done.description,
            "hub": hub,
        }),
        TabOutcome::AlreadyRunning(status) => json!({
            "alreadyRunning": true,
            "pid": status.pid,
            "hub": hub,
        }),
    })
}

/// How a hub is to be started, from the `start` a request names: `auto` when it names none.
pub(super) fn hub_start_of(input: &Value) -> Result<HubStart, String> {
    match input.get("start").and_then(Value::as_str).unwrap_or("auto") {
        "auto" => Ok(HubStart::Auto),
        "resume" => Ok(HubStart::Resume),
        "new" => Ok(HubStart::New),
        other => Err(format!("no such start: {other}")),
    }
}

/// The review bots' comments on a Jules task's PR, for the side sheet to choose from. Asked
/// for when a person opens the list, not on every poll: it is a round trip to GitHub.
pub(super) fn review_findings(server: &Server, id: &str) -> Result<Value, String> {
    Ok(json!({ "findings": jules_findings(&server.ctx, id)? }))
}

/// Post the chosen comments to the PR for Jules, in the name `gh` is signed in as.
pub(super) fn relay_findings(server: &Server, id: &str, body: &[u8]) -> Result<Value, String> {
    let input: Value = serde_json::from_slice(body).map_err(|e| format!("bad JSON: {e}"))?;
    let chosen = input
        .get("comments")
        .and_then(Value::as_array)
        .map(|ids| {
            ids.iter()
                .map(crate::jules::Chosen::read)
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()?
        .unwrap_or_default();
    jules_relay(
        &server.ctx,
        id,
        &chosen,
        input.get("note").and_then(Value::as_str),
    )
}

/// The board's 「再取得」: read the task's issue again, on a click and never on a poll.
pub(super) fn fetch_issue(server: &Server, id: &str) -> Result<Value, String> {
    let task = crate::task::fetch_issue(&server.ctx, id, false)?;
    Ok(json!({ "task": task }))
}

/// The board's 「PR を確認」: the same pass as `adj task refresh`, whose answer the page shows
/// in its log before it redraws.
pub(super) fn refresh_tasks(server: &Server) -> Result<Value, String> {
    let refreshed = crate::task::refresh(&server.ctx)?;
    Ok(crate::transport::wording::refresh_json(&refreshed))
}

pub(super) fn nudge_hub(server: &Server) -> Result<Value, String> {
    let handed = crate::task::nudge(&server.ctx)?;
    Ok(json!({ "handed": crate::mail::Handed::from(&handed) }))
}

pub(super) fn answer_gate(server: &Server, id: &str, body: &[u8]) -> Result<Value, String> {
    let input: Value = serde_json::from_slice(body).map_err(|e| format!("bad JSON: {e}"))?;
    let decision = input
        .get("decision")
        .and_then(Value::as_str)
        .ok_or("a decision is required")?;
    use crate::gate::{Decided, Offered};
    let decided = crate::gate::decide(
        &server.ctx,
        id,
        decision,
        input.get("choice").and_then(Value::as_str),
        input.get("comment").and_then(Value::as_str),
        // The cards pick a decision by column, not from the gate's options.
        Offered::Any,
    )
    .map_err(|e| e.message().to_string())?;
    Ok(match decided {
        Decided::Closed { gate, .. } => json!({ "gate": gate, "closed": true }),
        Decided::Answered { gate, told } => {
            json!({ "gate": gate, "present": told.is_present(), "woken": told.was_woken() })
        }
    })
}
