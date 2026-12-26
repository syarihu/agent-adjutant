use crate::mail::{NotWoken, Reached};
use crate::transport::wording::{WORKER_NOT_RUNNING, WORKER_RUNNING};
use serde_json::{Value, json};

use super::{
    chat_line_property, cwd_property, hub_property, repo_property, resolve_repo, string_key,
};

pub(super) fn definition() -> Value {
    json!({
        "name": "adjutant_tell",
        "description": "Leave a message for the worker in a worktree, and wake it if it is sitting there. This is the hub-to-worker direction: the address is the worktree, not a session, so it reaches whatever agent is working there whatever it is doing. Start the subject with `[question <id>]` when you need an answer back — that marker is what tells the worker it may reply.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "worktree": { "type": "string", "description": "Absolute path of the worktree." },
                "subject": { "type": "string", "description": "One line stating the point. `[question <id>]` asks for an answer; `[ack]` acknowledges; anything else is a notice." },
                "body": { "type": "string", "description": "The message. Markdown." },
                "from": { "type": "string", "description": "Who is speaking (default: this repository's hub name)." },
                "wake": { "type": "boolean", "description": "Whether to wake the worker. Defaults to automatic based on the subject: wakes for `[question <id>]`, gate answers and `[checkpoint` requests; delivers without waking for `[ack]` and plain notices." },
                "chatLine": chat_line_property("the hub's"),
                "reply": { "type": "boolean", "description": "true when this replies to something the worker raised itself (a report, a question, its `done`), not to its answer to a question of the hub's. Only the board's chat view reads it: the reply is shown where the matter began. It changes nothing about what is delivered or whether the worker is woken." },
                "repo": repo_property(),
                "hub": hub_property(),
                "cwd": cwd_property(),
            },
            "required": ["worktree", "subject", "body"],
        },
    })
}

pub(in crate::transport::mcp) fn call(args: &Value) -> Result<Value, String> {
    string_key(args, "worktree")?;
    string_key(args, "chatLine")?;
    let reply = match &args["reply"] {
        Value::Null => false,
        Value::Bool(reply) => *reply,
        _ => return Err("`reply` must be a boolean".to_string()),
    };
    let info = resolve_repo(args)?;
    let worktree = crate::infra::paths::expand_home(args["worktree"].as_str().unwrap_or(""));
    if !worktree.is_dir() {
        return Err(format!("no such worktree: {}", worktree.display()));
    }
    let subject = args["subject"].as_str().unwrap_or("").trim();
    let body = args["body"].as_str().unwrap_or("").trim();
    if subject.is_empty() || body.is_empty() {
        return Err("subject and body are both required".to_string());
    }
    let ctx = crate::registry::context_of(info)?;
    let from = args["from"]
        .as_str()
        .unwrap_or(&ctx.repo.hub_name)
        .to_string();
    let wake = args.get("wake").and_then(|v| v.as_bool());
    let said = crate::mail::tell_from_hub(
        &ctx,
        &worktree,
        &crate::mail::HubSays {
            from: &from,
            subject,
            body,
            wake,
            chat_line: args["chatLine"].as_str(),
            reply,
        },
    )?;
    let told = said.outcome;
    let (note, why) = match &told.reached {
        Reached::Woken => (
            "Woke the worker. Do not wait for a reply, go back to waiting.",
            None,
        ),
        Reached::Running {
            wake: NotWoken::NotNeeded,
        } => (
            "The worker is running; waking was skipped because this message needs no action. It will read this the next time it checks its outbox.",
            None,
        ),
        Reached::Running {
            wake: NotWoken::Held { why },
        } => (WORKER_RUNNING, why.as_ref()),
        Reached::NotRunning => (WORKER_NOT_RUNNING, None),
    };
    let note = match why {
        Some(why) => format!(
            "{} {note}",
            crate::transport::wording::wake_note_sentence(why)
        ),
        None => note.to_string(),
    };
    let mut out = json!({
        "worktree": worktree.to_string_lossy(),
        "outbox": told.path.to_string_lossy(),
        "present": told.is_present(),
        "woken": told.was_woken(),
        "note": note,
    });
    if let Some(why) = why {
        out["wakeNote"] = json!(why);
    }
    if let Some(why) = &said.log_warning {
        out["chatLogWarning"] = json!(crate::transport::wording::exchange_not_logged(why));
    }
    Ok(out)
}
