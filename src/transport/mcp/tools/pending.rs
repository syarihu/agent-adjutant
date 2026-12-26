use crate::mail;
use serde_json::{Value, json};
use std::path::Path;

use super::{
    chat_line_property, cwd_property, hub_property, repo_property, resolve_repo, string_key,
};

pub(super) fn definition() -> Value {
    json!({
        "name": "adjutant_pending",
        "description": "The messages waiting for a hub. action=list (default) summarises them, action=read returns one in full and marks it as looked at (the board shows it as read, not yet dealt with), action=ack files one away once it has been dealt with. A hub reads this at startup and again before going back to waiting.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["list", "read", "ack"], "description": "Default: list." },
                "name": { "type": "string", "description": "Message file name, as given by action=list. Required for read and ack." },
                "chatLine": ack_chat_line(),
                "repo": repo_property(),
                "hub": hub_property(),
                "cwd": cwd_property(),
            },
        },
    })
}

fn ack_chat_line() -> Value {
    let mut property = chat_line_property("the hub's");
    let description = property["description"].as_str().unwrap_or_default();
    property["description"] = json!(format!(
        "{description} With action=ack only: it is said to the worker that sent the message."
    ));
    property
}

pub(in crate::transport::mcp) fn call(args: &Value) -> Result<Value, String> {
    for key in ["action", "name", "chatLine"] {
        string_key(args, key)?;
    }
    let info = resolve_repo(args)?;
    let root = crate::registry::state_root(Some(Path::new(&info.main)));
    let action = args["action"].as_str().unwrap_or("list");
    match action {
        "list" => {
            let pending = mail::pending(&root, &info.slug);
            let entries: Vec<Value> = pending
                .messages
                .into_iter()
                .map(|e| {
                    json!({"name": e.name, "from": e.from, "worktree": e.worktree,
                           "kind": e.kind, "subject": e.subject})
                })
                .collect();
            Ok(json!({
                "hubName": info.hub_name,
                "dir": pending.dir.to_string_lossy(),
                "count": entries.len(),
                "messages": entries,
            }))
        }
        "read" => {
            let name = args["name"].as_str().unwrap_or("");
            Ok(json!({ "name": name, "content": mail::read(&root, &info.slug, name)? }))
        }
        "ack" => {
            let name = args["name"].as_str().unwrap_or("");
            let acked = mail::ack_with_line(&root, &info.slug, name, args["chatLine"].as_str())?;
            let mut out = json!({ "name": name, "archived": acked.path.to_string_lossy() });
            if let Some(why) = &acked.log_warning {
                out["chatLogWarning"] = json!(crate::transport::wording::exchange_not_logged(why));
            }
            Ok(out)
        }
        other => Err(format!("action must be list, read or ack: {other}")),
    }
}
