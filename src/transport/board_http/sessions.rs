//! The session routes whose operations answer a value rather than JSON: reopening, restarting
//! and opening a session, starting one with no task, linking one to a task, removing its
//! worktree, its worktree's git state and a Markdown file in it. Each reads the request, calls the board, and words
//! the answer. It also holds the body readers `input_of` and `text`, which `handlers` borrows.

use std::io::Write;

use serde_json::{Value, json};

use crate::board::session::{
    AgentMove, Answer, BranchRemoval, CleanUp, CleanUpRequest, Keep, LinkSession, Loss, OpenedIn,
    StartSession, answer_prompt, checkpoint_close, checkpoint_start, clean_up, inbox_name,
    keep_session, link, move_agent, open, restart, resume, start,
};
use crate::board::view::{
    find_session, session_exchange_of, session_git, session_last_message, session_skills_of,
    session_suggestion_of, session_talk_of,
};
use crate::board::{Server, settings_now};
use crate::infra::http::{self, Request};
use crate::lifecycle::worker::{LinkTo, MoveStage};
use crate::mail::Handed;
use crate::task::NewTask;

pub(super) fn input_of(body: &[u8]) -> Result<Value, String> {
    let input: Value = match body.is_empty() {
        true => json!({}),
        false => serde_json::from_slice(body).map_err(|e| format!("bad JSON: {e}"))?,
    };
    match input.is_object() {
        true => Ok(input),
        false => Err("expected an object".to_string()),
    }
}

/// A string field, trimmed; blank and `null` are absent. Anything that is not a string is
/// refused rather than read as absent, as `TaskPatch::from_json` does for a task update.
pub(super) fn text<'a>(input: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(v)) => Ok(Some(v.trim()).filter(|s| !s.is_empty())),
        Some(other) => Err(format!("{key} has to be a string, not {other}")),
    }
}

/// The body is refused before the session is looked up, as the operation did when it read it.
pub(super) fn resume_session(server: &Server, id: &str, body: &[u8]) -> Result<Value, String> {
    input_of(body)?;
    let done = resume(server, id)?;
    Ok(json!({
        "resumed": true,
        "description": done.description,
        "hub": done.hub,
        "hubRunning": done.hub_running,
        "checkpointWarning": done
            .checkpoint_unmarked
            .as_ref()
            .map(crate::transport::wording::checkpoint_not_marked),
    }))
}

pub(super) fn restart_session(server: &Server, id: &str, body: &[u8]) -> Result<Value, String> {
    input_of(body)?;
    let done = restart(server, id)?;
    Ok(json!({
        "restarted": true,
        "wasRunning": done.was_running,
        "description": done.description,
        "hub": done.hub,
        "hubRunning": done.hub_running,
        "checkpointWarning": done
            .checkpoint_unmarked
            .as_ref()
            .map(crate::transport::wording::checkpoint_not_marked),
    }))
}

pub(super) fn checkpoint_close_session(
    server: &Server,
    id: &str,
    body: &[u8],
) -> Result<Value, String> {
    input_of(body)?;
    let asked = checkpoint_close(server, id)?;
    Ok(json!({
        "requested": true,
        "task": asked.task,
        "woken": asked.woken,
        "description": match asked.woken {
            true => "asked the worker to save its state; the tab closes once it has",
            false => "left the request for the worker to find; the tab closes once it has saved its state",
        },
    }))
}

pub(super) fn start_from_checkpoint_session(
    server: &Server,
    id: &str,
    body: &[u8],
) -> Result<Value, String> {
    input_of(body)?;
    let done = checkpoint_start(server, id)?;
    Ok(json!({
        "started": true,
        "description": done.description,
        "hub": done.hub,
        "hubRunning": done.hub_running,
        "checkpointWarning": done
            .checkpoint_unmarked
            .as_ref()
            .map(crate::transport::wording::checkpoint_not_marked),
    }))
}

/// `{agent, save}`: a bad body is refused before the session is looked up.
pub(super) fn move_agent_session(server: &Server, id: &str, body: &[u8]) -> Result<Value, String> {
    let input = input_of(body)?;
    let agent = text(&input, "agent")?.ok_or("agent is required")?;
    let save = match input.get("save") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(save)) => *save,
        Some(other) => return Err(format!("save has to be true or false, not {other}")),
    };
    let moved = move_agent(server, id, agent, save).map_err(|failure| match failure.stage {
        MoveStage::AfterClose => {
            crate::transport::wording::move_failed(failure.retry.as_deref(), &failure.why)
        }
        MoveStage::Refused | MoveStage::Later | MoveStage::BeforeClose => failure.why,
    })?;
    Ok(match moved {
        AgentMove::Asked(asked) => json!({
            "requested": true,
            "task": asked.task,
            "woken": asked.woken,
            "description": "asked the worker to save its state; the task moves once it has",
        }),
        AgentMove::Moved(done) => json!({
            "moved": true,
            "description": done.description,
            "hub": done.hub,
            "hubRunning": done.hub_running,
            "checkpointWarning": done
                .checkpoint_unmarked
                .as_ref()
                .map(crate::transport::wording::checkpoint_not_marked),
        }),
    })
}

pub(super) fn open_session(server: &Server, id: &str) -> Result<Value, String> {
    let opened = open(server, id)?;
    let terminal = match opened.terminal {
        OpenedIn::Attach => "terminal.attach",
        OpenedIn::ITerm2 => "iTerm2",
    };
    Ok(json!({
        "opened": true,
        "description": format!("opened {id} in {terminal}"),
        "session": opened.session,
        "window": opened.window,
    }))
}

pub(super) fn git_of_session(server: &Server, id: &str) -> Result<Value, String> {
    match session_git(server, id)? {
        Some(state) => {
            serde_json::to_value(state).map_err(|e| format!("cannot describe the worktree: {e}"))
        }
        // Only a gone worktree comes here, so the usual path still looks the session up once.
        None => {
            let session = find_session(server, &settings_now(server), id)?;
            Err(format!("{} does not exist", session.worktree))
        }
    }
}

/// The whole last message of a session's agent, as `{sessionId, at, text, whole}`.
pub(super) fn last_message_of_session(server: &Server, id: &str) -> Result<Value, String> {
    let read = session_last_message(server, id)?;
    Ok(json!({
        "sessionId": read.session_id,
        "at": read.at,
        "text": read.text,
        "whole": read.whole,
    }))
}

/// `after` of `/api/sessions/<id>/talk`: 0 when absent or blank, a whole number otherwise.
fn parse_after(raw: Option<&str>) -> Result<u64, String> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(0);
    };
    if !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err("after must be a whole number".to_string());
    }
    raw.parse::<u64>()
        .map_err(|_| "after must be a whole number".to_string())
}

/// The conversation log of a session's agent after `after`, as
/// `{sessionId, entries: [{seq, at, kind, text, failed, notice?}], last, now}`. `after` is validated before
/// the session is looked up so bad input is refused without side effects.
pub(super) fn talk_of_session(
    server: &Server,
    id: &str,
    after: Option<&str>,
) -> Result<Value, String> {
    let after = parse_after(after)?;
    let read = session_talk_of(server, id, after)?;
    let entries: Vec<Value> = read.entries.iter().map(talk_entry_json).collect();
    Ok(json!({
        "sessionId": read.session_id,
        "entries": entries,
        "last": read.last,
        "now": crate::infra::clock::now_secs(),
    }))
}

/// The prompt suggestion currently shown in a session's tmux pane, as `{suggestion}`.
pub(super) fn suggestion_of_session(server: &Server, id: &str) -> Result<Value, String> {
    let suggestion = session_suggestion_of(server, id)?;
    Ok(json!({ "suggestion": suggestion }))
}

/// The skills available in a Claude Code session's log, as `{skills: [{name, description}]}`.
pub(super) fn skills_of_session(server: &Server, id: &str) -> Result<Value, String> {
    let skills = session_skills_of(server, id)?;
    Ok(json!({ "skills": skills }))
}

/// What passed between the session's hub and its workers after `after`, as
/// `{entries, last, hub, personas}`. `after` is validated before the session is looked up.
pub(super) fn exchange_of_session(
    server: &Server,
    id: &str,
    after: Option<&str>,
) -> Result<Value, String> {
    let after = parse_after(after)?;
    let read = session_exchange_of(server, id, after)?;
    serde_json::to_value(read).map_err(|e| format!("cannot describe the exchange: {e}"))
}

/// One log entry as the page reads it: `failed` is always there, unlike in the stored line;
/// `notice` (`started` / `resumed`, or `other` for a value from a newer binary) only when the
/// entry has one.
fn talk_entry_json(entry: &crate::registry::TalkEntry) -> Value {
    let mut value = json!({
        "seq": entry.seq,
        "at": entry.at,
        "kind": entry.kind,
        "text": entry.text,
        "failed": entry.failed,
    });
    if let Some(notice) = entry.notice {
        value["notice"] = json!(notice);
    }
    value
}

/// `GET /api/sessions/<id>/markdown?path=...`, as `{path, text, modified}`. The token has to
/// come as a header, as `serve_report` asks: the page reads the file with `fetch`, and a path
/// the agent printed must never lead a tab to an address that holds the token. Each refusal has
/// its own status and a `reason` the page words itself; an answer with no `reason` (a refused token, a missing path) is shown as the
/// server said it.
#[cfg(unix)]
pub(super) fn serve_session_markdown(
    server: &Server,
    id: &str,
    req: &Request,
    out: &mut impl Write,
) -> std::io::Result<()> {
    use crate::board::view::{MarkdownRefusal, session_markdown};

    let (status, answer) = if req.header("X-Adjutant-Token").is_none() {
        // No `reason`: a refused token is not one of the file's refusals, and the page must not word it as one.
        (
            403,
            json!({ "error": "a file is read through the board page" }),
        )
    } else if req
        .param("path")
        .is_some_and(|path| path.contains('\u{FFFD}'))
    {
        // Before any lookup. The query is decoded lossily, so a byte that is not UTF-8 arrives as U+FFFD, which is also what a file name
        // may hold; the two cannot be told apart here, and a name with that character is too rare to be worth a guess.
        (
            400,
            json!({ "error": "path is not valid UTF-8", "reason": "bad-path" }),
        )
    } else if let Some(path) = req.param("path") {
        match session_markdown(server, id, path) {
            Ok(read) => (
                200,
                json!({ "path": read.path, "text": read.text, "modified": read.modified }),
            ),
            Err(refusal) => {
                let (status, reason, why) = match refusal {
                    MarkdownRefusal::NoSession(why) => (404, "no-session", why),
                    MarkdownRefusal::NotFound => (404, "not-found", "no such file".to_string()),
                    MarkdownRefusal::NotMarkdown => {
                        (400, "not-markdown", "only .md files are shown".to_string())
                    }
                    MarkdownRefusal::Outside => (
                        403,
                        "outside",
                        "that file is outside this session's worktree, or inside a .git directory or another checkout".to_string(),
                    ),
                    MarkdownRefusal::NotRegular => {
                        (400, "not-regular", "that is not a regular file".to_string())
                    }
                    MarkdownRefusal::TooLarge => {
                        (413, "too-large", "that file is larger than 1 MiB".to_string())
                    }
                    MarkdownRefusal::NotUtf8 => {
                        (400, "not-utf8", "that file is not UTF-8 text".to_string())
                    }
                };
                (status, json!({ "error": why, "reason": reason }))
            }
        }
    } else {
        (400, json!({ "error": "path is required" }))
    };
    http::json(out, status, &answer.to_string())
}

/// Reading a file this way is for unix only (the open is without waiting and without
/// following a link), so elsewhere the route is not there.
#[cfg(not(unix))]
pub(super) fn serve_session_markdown(
    _server: &Server,
    _id: &str,
    _req: &Request,
    out: &mut impl Write,
) -> std::io::Result<()> {
    super::routes::no_such_route(out)
}

/// Ask a hub to start a session with no task. The body is read before the board is asked, so a
/// body wrong in any way is refused before the agent, the name, the worker limit or the hub is
/// looked at.
pub(super) fn start_session(server: &Server, body: &[u8]) -> Result<Value, String> {
    let input = input_of(body)?;
    // Optional: the worker greets the person and waits when there is none.
    let instruction = text(&input, "instruction")?.unwrap_or("");
    // The brief writes a missing instruction as `-`, so the hub could not tell this one apart.
    if instruction.trim() == "-" {
        return Err("an instruction of only `-` means no instruction; leave it empty".to_string());
    }
    let request = StartSession {
        instruction: instruction.to_string(),
        agent: text(&input, "agent")?.map(str::to_string),
        chosen_agent: text(&input, "chosenAgent")?.map(str::to_string),
        worktree_name: text(&input, "worktreeName")?.map(str::to_string),
        hub: text(&input, "hub")?.map(str::to_string),
    };
    let asked = start(server, request)?;
    let mut reply = json!({
        "handed": Handed::from(&asked.delivered),
        "hubStarted": matches!(asked.hub_started, Ok(true)),
        "worktreeName": asked.worktree_name,
        "hub": asked.hub,
        "message": inbox_name(&asked.delivered),
    });
    if let Err(e) = &asked.hub_started {
        reply["hubStartError"] = json!(e);
    }
    Ok(reply)
}

/// Join a session to a task. The body is read before the session is looked up, so a body wrong
/// in any way is refused before an unknown session or hub.
pub(super) fn link_session(server: &Server, id: &str, body: &[u8]) -> Result<Value, String> {
    let input = input_of(body)?;
    let hub = text(&input, "hub")?.map(str::to_string);
    let to = match (text(&input, "task")?, input.get("newTask")) {
        (Some(_), Some(_)) => return Err("give either task or newTask, not both".to_string()),
        (Some(task_id), None) => {
            // An existing task already has its issue or its reason not to; only a task made by
            // this link can ask the hub to file one.
            if text(&input, "kind")? == Some("file-and-start") {
                return Err(
                    "file-and-start needs a newTask: an existing task is not filed".to_string(),
                );
            }
            LinkTo::Existing(task_id.to_string())
        }
        (None, Some(new_task)) => {
            let mut fields = new_task
                .as_object()
                .cloned()
                .ok_or("newTask has to be an object")?;
            // What the link decides itself, whatever the caller sent: removed before the
            // rest is read, so that junk in them is not refused.
            fields.remove("worktreeName");
            fields.remove("status");
            fields.remove("worktree");
            LinkTo::New(Box::new(NewTask::from_json(&Value::Object(fields))?))
        }
        (None, None) => return Err("a task or a newTask is required".to_string()),
    };
    let phase = text(&input, "phase")?.map(str::to_string);
    let linked = link(server, id, LinkSession { hub, to, phase })?;
    let mut reply = json!({
        "task": &linked.task,
        "session": { "id": linked.session, "task": linked.task.id, "hub": linked.hub },
    });
    let mut warnings = linked.warnings.clone();
    if let Some(why) = &linked.issue_unread {
        warnings.push(crate::transport::wording::issue_unread(why));
    }
    if !warnings.is_empty() {
        reply["warnings"] = json!(warnings);
    }
    match &linked.file_issue {
        None => {}
        Some(Ok(asked)) => {
            reply["fileIssue"] = json!({
                "handed": Handed::from(&asked.delivered),
                "message": inbox_name(&asked.delivered),
            });
            reply["hubStarted"] = json!(matches!(asked.hub_started, Ok(true)));
            if let Err(e) = &asked.hub_started {
                reply["hubStartError"] = json!(e);
            }
        }
        Some(Err(e)) => reply["fileIssueError"] = json!(e),
    }
    Ok(reply)
}

/// Remove a session's worktree. A removal that would lose work is answered 200 with
/// `removed: false` and the reasons, like `closed: false` is: the page keeps only `error` from
/// a non-2xx answer, and the reasons are what the person needs to decide whether to force.
///
/// The body is read before the session is looked up, as the operation did.
pub(super) fn clean_up_session(server: &Server, id: &str, body: &[u8]) -> Result<Value, String> {
    let input = input_of(body)?;
    let force = match input.get("force") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(force)) => *force,
        Some(other) => return Err(format!("force has to be true or false, not {other}")),
    };
    let confirm = text(&input, "confirm")?.map(str::to_string);
    match clean_up(server, id, CleanUpRequest { force, confirm })? {
        CleanUp::Kept {
            reasons,
            git,
            closed,
            not_closed_reason,
        } => {
            let mut reply = json!({
                "removed": false,
                "reasons": reasons.iter().map(loss_of).collect::<Vec<_>>(),
                "git": git,
            });
            if let Some(closed) = closed {
                reply["closed"] = json!(closed);
            }
            if let Some(reason) = not_closed_reason {
                reply["notClosedReason"] = json!(reason);
            }
            Ok(reply)
        }
        CleanUp::Removed(done) => {
            let branch = match &done.branch {
                Some(BranchRemoval {
                    name,
                    deleted: Ok(()),
                }) => json!({ "name": name, "deleted": true }),
                Some(BranchRemoval {
                    name,
                    deleted: Err(e),
                }) => json!({ "name": name, "deleted": false, "error": e }),
                None => json!({ "name": Value::Null, "deleted": false }),
            };
            let hooks: Vec<Value> = done
                .hooks
                .iter()
                .map(|hook| match &hook.result {
                    Ok(()) => json!({ "command": hook.command, "ok": true }),
                    Err(e) => json!({ "command": hook.command, "ok": false, "error": e }),
                })
                .collect();
            let mut reply = json!({
                "removed": true,
                "forced": done.forced,
                "closed": done.closed,
                "branch": branch,
                "tasks": done.tasks,
                "hooks": hooks,
            });
            if let Some(reason) = &done.not_closed_reason {
                reply["notClosedReason"] = json!(reason);
            }
            if !done.warnings.is_empty() {
                reply["warnings"] = json!(done.warnings);
            }
            if !done.task_errors.is_empty() {
                reply["taskErrors"] = done
                    .task_errors
                    .iter()
                    .map(|(id, error)| json!({ "id": id, "error": error }))
                    .collect();
            }
            Ok(reply)
        }
    }
}

/// Keep a session instead of cleaning it up. Answered with its own statuses, since the page
/// tells an unknown session (404) from one that cannot be kept (400) from a record that could
/// not be written (500): 200 `{"kept": true}` on success.
pub(super) fn keep_session_answer(server: &Server, id: &str) -> (u16, Value) {
    match keep_session(server, id) {
        Keep::Kept => (200, json!({ "kept": true })),
        Keep::NoSuchSession => (404, json!({ "error": format!("no such session: {id}") })),
        Keep::Refused(why) => (400, json!({ "error": why })),
        Keep::Failed(e) => (500, json!({ "error": e })),
    }
}

fn loss_of(loss: &Loss) -> Value {
    match loss {
        Loss::Git(e) => json!({ "kind": "git", "detail": e }),
        Loss::Uncommitted {
            files,
            insertions,
            deletions,
        } => json!({
            "kind": "uncommitted",
            "detail": format!("{files} changed file(s), +{insertions} -{deletions} lines"),
        }),
        Loss::Untracked(n) => json!({
            "kind": "untracked",
            "detail": format!("{n} untracked path(s)"),
        }),
        Loss::Unpushed(n) => json!({
            "kind": "unpushed",
            "detail": format!("{n} commit(s) no remote has"),
        }),
    }
}

pub(super) fn answer_prompt_answer(server: &Server, id: &str, body: &[u8]) -> (u16, Value) {
    let input = match input_of(body) {
        Ok(v) => v,
        Err(e) => return (400, json!({ "error": e })),
    };
    let seen_id = match text(&input, "id") {
        Ok(Some(s)) => s,
        Ok(None) => return (400, json!({ "error": "id is required" })),
        Err(e) => return (400, json!({ "error": e })),
    };
    let key = match text(&input, "key") {
        Ok(Some(s)) => s,
        Ok(None) => return (400, json!({ "error": "key is required" })),
        Err(e) => return (400, json!({ "error": e })),
    };
    match answer_prompt(server, id, seen_id, key) {
        Answer::Sent => (200, json!({ "sent": true })),
        Answer::NoSuchSession => (404, json!({ "error": format!("no such session: {id}") })),
        Answer::Gone => (
            409,
            json!({ "error": "the question is no longer on screen" }),
        ),
        Answer::NotAnOption => (400, json!({ "error": "key is not an option" })),
        Answer::Refused(why) => (400, json!({ "error": why })),
        Answer::Failed(e) => (500, json!({ "error": e })),
    }
}
