//! The hooks adjutant wants from the agents it starts: which events, and the command each one
//! runs.
//!
//! What a hook does with its payload is `adj hook claude`'s business (`transport::cli::hook`);
//! this is only the table that makes Claude Code call it, as the settings file passed with
//! `--settings`.

use crate::infra::paths::{agy_config_dir_from, claude_config_dir_from, codex_home_from};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

use crate::infra::template::sh_quote;

/// The events that reach `adj hook claude`, and the tool matcher the three tool events carry.
///
/// Every entry runs the same command, since the receiver reads the event from the payload's
/// `hook_event_name`. No hook is `async`: the receiver is quick and a hook that is not waited
/// for is one whose events can arrive out of order.
pub const CLAUDE_EVENTS: &[(&str, Option<&str>)] = &[
    ("SessionStart", None),
    ("UserPromptSubmit", None),
    ("PostToolUse", Some("*")),
    ("PostToolUseFailure", Some("*")),
    ("PermissionRequest", Some("*")),
    ("Notification", None),
    ("Stop", None),
    ("StopFailure", None),
    ("SessionEnd", None),
    ("SubagentStart", None),
    ("SubagentStop", None),
];

/// The events that reach `adj hook codex`. Codex reads `hooks.json` with the same shape as Claude
/// Code's; `Interrupt` is the turn being cut short, which Claude Code reports as no event at all.
/// A Codex that predates `Interrupt` ignores the key, so it is listed unconditionally.
pub const CODEX_EVENTS: &[(&str, Option<&str>)] = &[
    ("SessionStart", None),
    ("UserPromptSubmit", None),
    ("PostToolUse", Some("*")),
    ("PermissionRequest", Some("*")),
    ("Stop", None),
    ("Interrupt", None),
    ("SessionEnd", None),
    ("SubagentStart", None),
    ("SubagentStop", None),
];

/// The events that reach `adj hook agy`. Antigravity's `~/.gemini/config/hooks.json` is a map of
/// hook names to event arrays: session/turn events (`None`) take flat handler objects, while tool
/// events (`Some("*")`) take matcher groups.
pub const AGY_EVENTS: &[(&str, Option<&str>)] = &[
    ("SessionStart", None),
    ("PreInvocation", None),
    ("PreToolUse", Some("*")),
    ("PostToolUse", Some("*")),
    ("Stop", None),
];

/// The top-level hook name `adj setup agy` writes into Antigravity's `hooks.json`.
pub const AGY_HOOK_NAME: &str = "adjutant";

/// An agent whose user-level hooks file `adj setup` edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlobalHookAgent {
    Claude,
    Codex,
    Agy,
}

impl GlobalHookAgent {
    /// The word after `adj hook`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Agy => "agy",
        }
    }

    pub fn events(self) -> &'static [(&'static str, Option<&'static str>)] {
        match self {
            Self::Claude => CLAUDE_EVENTS,
            Self::Codex => CODEX_EVENTS,
            Self::Agy => AGY_EVENTS,
        }
    }

    fn display(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Agy => "Antigravity",
        }
    }
}

/// The handler `timeout` (seconds) an event needs, where the agent's default is too short. Codex
/// gives `SessionEnd` 1 s by default and 3 s at most, and `adj hook` (a git lookup and the ledger
/// lock) must not be killed before it has removed the row.
fn handler_timeout(agent: GlobalHookAgent, event: &str) -> Option<u64> {
    match (agent, event) {
        (GlobalHookAgent::Codex, "SessionEnd") => Some(3),
        _ => None,
    }
}

const GUARD_OPEN: &str = "[ ! -x ";
const GUARD_MID: &str = " ] || ";

/// The command every hook runs: `exe hook claude`, which always exits 0.
///
/// Claude Code treats exit 2 as blocking (on `Stop` it keeps the agent from stopping) and any
/// other non-zero exit as a hook error. A binary that is gone, or too old to know `adj hook`
/// (clap refuses unknown arguments with exit 2), must therefore leave a running session's hooks
/// doing nothing rather than doing harm. The path is quoted wherever it appears: one with a
/// space would otherwise turn every hook into a no-op that the guard hides.
pub fn claude_hook_command(exe: &str) -> String {
    guarded(exe, "hook claude")
}

/// `claude_hook_command` for the entries `adj setup <agent>` writes into that agent's global
/// hooks file: the same, with `--global` marking them as adjutant's so they can be found again.
pub fn global_hook_command(exe: &str, agent: GlobalHookAgent) -> String {
    guarded(exe, &format!("hook {} --global", agent.name()))
}

fn guarded(exe: &str, args: &str) -> String {
    let quoted = sh_quote(exe);
    format!("{GUARD_OPEN}{quoted}{GUARD_MID}{quoted} {args} || true")
}

/// The settings file for `--settings`: `command` under every event of `CLAUDE_EVENTS`.
pub fn claude_settings(command: &str) -> Value {
    let hooks: serde_json::Map<String, Value> = CLAUDE_EVENTS
        .iter()
        .map(|(event, matcher)| {
            let mut entry = serde_json::Map::new();
            if let Some(matcher) = matcher {
                entry.insert("matcher".to_string(), json!(matcher));
            }
            entry.insert(
                "hooks".to_string(),
                json!([{ "type": "command", "command": command }]),
            );
            (event.to_string(), json!([Value::Object(entry)]))
        })
        .collect();
    json!({ "hooks": hooks })
}

/// The binary a settings file written by `claude_settings` calls, read back out of its first
/// command. `None` for a file that is not one: it is somebody else's, or from a different
/// version of this table.
pub fn binary_of(settings: &Value) -> Option<String> {
    let (event, _) = CLAUDE_EVENTS.first()?;
    let command = settings
        .get("hooks")?
        .get(event)?
        .get(0)?
        .get("hooks")?
        .get(0)?
        .get("command")?
        .as_str()?;
    let rest = command.strip_prefix(GUARD_OPEN)?;
    let (exe, rest) = unquote_word(rest)?;
    rest.starts_with(GUARD_MID).then_some(exe)
}

/// One shell word, as `sh_quote` writes it, and what follows it.
fn unquote_word(text: &str) -> Option<(String, &str)> {
    let mut word = String::new();
    let mut chars = text.char_indices().peekable();
    let mut quoted = false;
    while let Some((at, c)) = chars.next() {
        match (quoted, c) {
            (false, '\'') => quoted = true,
            (true, '\'') => quoted = false,
            (false, '\\') => word.push(chars.next()?.1),
            (false, c) if c.is_whitespace() => return Some((word, &text[at..])),
            (_, c) => word.push(c),
        }
    }
    (!quoted).then_some((word, ""))
}

/// Whether `command` is one `global_hook_command` wrote for `agent`, whatever binary it names: the
/// whole guarded form `[ ! -x P ] || P hook <agent> --global || true`, or the bare `P hook <agent>
/// --global` (optionally `|| true`) with nothing before it. Read by words and anchored at both
/// ends, so a user's `echo x; adj hook claude --global` or `echo adj hook claude --global` is not
/// taken for ours, and neither is the other agent's entry. Only single quotes are understood, the
/// only ones adjutant writes; a command with an unbalanced one is not ours.
pub fn is_global_hook_command(command: &str, agent: GlobalHookAgent) -> bool {
    let mut words = Vec::new();
    let mut rest = command.trim_start();
    while !rest.is_empty() {
        let Some((word, after)) = unquote_word(rest) else {
            return false;
        };
        words.push(word);
        rest = after.trim_start();
    }
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let flag = ["hook", agent.name(), "--global"];
    match words.as_slice() {
        ["[", "!", "-x", path, "]", "||", again, rest @ ..] => {
            !path.is_empty() && path == again && rest == [flag[0], flag[1], flag[2], "||", "true"]
        }
        [path, rest @ ..] => {
            !path.is_empty()
                && rest.starts_with(&flag)
                && matches!(&rest[flag.len()..], [] | ["||", "true"])
        }
        [] => false,
    }
}

fn shape(agent: GlobalHookAgent) -> String {
    format!(
        "its \"hooks\" table is not the shape {} reads",
        agent.display()
    )
}

/// The `hooks` table of a settings file, when there is one and it is an object.
fn hooks_table(
    settings: &Value,
    agent: GlobalHookAgent,
) -> Result<Option<&serde_json::Map<String, Value>>, String> {
    let root = settings
        .as_object()
        .ok_or_else(|| "the settings are not a JSON object".to_string())?;
    match root.get("hooks") {
        None => Ok(None),
        Some(Value::Object(hooks)) => Ok(Some(hooks)),
        Some(_) => Err(format!("{}: \"hooks\" is not an object", shape(agent))),
    }
}

fn not_an_array(event: &str, agent: GlobalHookAgent) -> String {
    format!("{}: \"hooks.{event}\" is not an array", shape(agent))
}

/// The `command` of every handler in the groups of one event that is ours.
fn ours_in(groups: &mut [Value], agent: GlobalHookAgent) -> impl Iterator<Item = &mut Value> {
    groups
        .iter_mut()
        .filter_map(|group| group.get_mut("hooks")?.as_array_mut())
        .flat_map(|handlers| handlers.iter_mut())
        .filter(move |handler| is_ours(handler, agent))
}

fn is_ours(handler: &Value, agent: GlobalHookAgent) -> bool {
    handler
        .get("command")
        .and_then(Value::as_str)
        .is_some_and(|command| is_global_hook_command(command, agent))
}

/// The user-level hooks file of `agent`, which `adj setup` writes: `settings.json` in the
/// Claude config directory, `hooks.json` in Codex's, and Antigravity's under `~/.gemini`.
/// `claude_dir` and `codex_home` are `CLAUDE_CONFIG_DIR` and `CODEX_HOME` as read.
pub fn global_hooks_path(
    agent: GlobalHookAgent,
    claude_dir: Option<&str>,
    codex_home: Option<&str>,
    home: &Path,
) -> PathBuf {
    match agent {
        GlobalHookAgent::Claude => claude_config_dir_from(claude_dir, home).join("settings.json"),
        GlobalHookAgent::Codex => codex_home_from(codex_home, home).join("hooks.json"),
        GlobalHookAgent::Agy => agy_config_dir_from(home).join("hooks.json"),
    }
}

/// How many handlers in `settings` are ours.
pub fn count_global_hooks(settings: &Value, agent: GlobalHookAgent) -> usize {
    if agent == GlobalHookAgent::Agy {
        return count_agy_hooks(settings);
    }
    let Ok(Some(hooks)) = hooks_table(settings, agent) else {
        return 0;
    };
    hooks
        .values()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|group| group.get("hooks")?.as_array())
        .flatten()
        .filter(|handler| is_ours(handler, agent))
        .count()
}

/// `settings` with `command` under every event of `agent`'s table, next to whatever is there.
///
/// An event that already has one of our handlers has its command rewritten in place (the binary
/// may have moved); the others get a group of their own, never a handler inside a group the user
/// wrote. Nothing is ever removed. A settings file that is not the shape the agent reads is
/// refused rather than repaired, since the user's hooks in it are not ours to reinterpret.
pub fn add_global_hooks(
    settings: &Value,
    command: &str,
    agent: GlobalHookAgent,
) -> Result<Value, String> {
    if agent == GlobalHookAgent::Agy {
        return add_agy_hooks(settings, command);
    }
    hooks_table(settings, agent)?;
    let mut out = settings.clone();
    let hooks = out
        .as_object_mut()
        .and_then(|root| {
            root.entry("hooks")
                .or_insert_with(|| json!({}))
                .as_object_mut()
        })
        .ok_or_else(|| "the settings are not a JSON object".to_string())?;
    for (event, matcher) in agent.events() {
        let groups = hooks
            .entry(event.to_string())
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or_else(|| not_an_array(event, agent))?;
        if let Some(handler) = ours_in(groups, agent).next() {
            handler["command"] = json!(command);
            if let Some(timeout) = handler_timeout(agent, event) {
                handler["timeout"] = json!(timeout);
            }
            continue;
        }
        let mut group = serde_json::Map::new();
        if let Some(matcher) = matcher {
            group.insert("matcher".to_string(), json!(matcher));
        }
        let mut handler = json!({ "type": "command", "command": command });
        if let Some(timeout) = handler_timeout(agent, event) {
            handler["timeout"] = json!(timeout);
        }
        group.insert("hooks".to_string(), json!([handler]));
        groups.push(Value::Object(group));
    }
    Ok(out)
}

/// `settings` without the handlers `add_global_hooks` wrote for `agent`, and how many that was. A
/// group or an event left empty by it goes too; one that was empty before is left alone, and so is
/// everything else.
pub fn remove_global_hooks(
    settings: &Value,
    agent: GlobalHookAgent,
) -> Result<(Value, usize), String> {
    if agent == GlobalHookAgent::Agy {
        return remove_agy_hooks(settings);
    }
    let Some(table) = hooks_table(settings, agent)? else {
        return Ok((settings.clone(), 0));
    };
    if let Some((event, _)) = table.iter().find(|(_, groups)| !groups.is_array()) {
        return Err(not_an_array(event, agent));
    }
    let mut out = settings.clone();
    let mut removed = 0;
    let hooks = out["hooks"].as_object_mut().expect("checked above");
    let mut emptied = Vec::new();
    for (event, groups) in hooks.iter_mut() {
        let groups = groups.as_array_mut().expect("checked above");
        let mut here = 0;
        groups.retain_mut(|group| {
            let Some(handlers) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
                return true;
            };
            let had = handlers.len();
            handlers.retain(|handler| !is_ours(handler, agent));
            here += had - handlers.len();
            !(handlers.is_empty() && had > 0)
        });
        if here > 0 && groups.is_empty() {
            emptied.push(event.clone());
        }
        removed += here;
    }
    for event in emptied {
        hooks.remove(&event);
    }
    Ok((out, removed))
}

fn agy_shape_err(detail: &str) -> String {
    format!("its hooks table is not the shape Antigravity reads: {detail}")
}

fn validate_agy_root(settings: &Value) -> Result<&serde_json::Map<String, Value>, String> {
    let root = settings
        .as_object()
        .ok_or_else(|| "the settings are not a JSON object".to_string())?;
    for (name, entry) in root {
        if name == "$schema" && entry.is_string() {
            continue;
        }
        if !entry.is_object() {
            return Err(agy_shape_err(&format!("{name:?} is not an object")));
        }
    }
    Ok(root)
}

fn count_agy_hooks(settings: &Value) -> usize {
    let Ok(root) = validate_agy_root(settings) else {
        return 0;
    };
    let mut count = 0;
    for entry in root.values().filter_map(Value::as_object) {
        for (key, value) in entry {
            if key == "enabled" {
                continue;
            }
            let Some(items) = value.as_array() else {
                continue;
            };
            for item in items {
                if is_ours(item, GlobalHookAgent::Agy) {
                    count += 1;
                } else if let Some(handlers) = item.get("hooks").and_then(Value::as_array) {
                    count += handlers
                        .iter()
                        .filter(|handler| is_ours(handler, GlobalHookAgent::Agy))
                        .count();
                }
            }
        }
    }
    count
}

fn add_agy_hooks(settings: &Value, command: &str) -> Result<Value, String> {
    validate_agy_root(settings)?;
    let mut out = settings.clone();
    let root = out
        .as_object_mut()
        .ok_or_else(|| "the settings are not a JSON object".to_string())?;
    let entry = root
        .entry(AGY_HOOK_NAME.to_string())
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| agy_shape_err(&format!("{AGY_HOOK_NAME:?} is not an object")))?;
    for (event, matcher) in AGY_EVENTS {
        let items = entry
            .entry(event.to_string())
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or_else(|| {
                agy_shape_err(&format!("\"{AGY_HOOK_NAME}.{event}\" is not an array"))
            })?;
        if let Some(matcher) = matcher {
            if let Some(handler) = ours_in(items, GlobalHookAgent::Agy).next() {
                handler["command"] = json!(command);
                continue;
            }
            items.push(json!({
                "matcher": matcher,
                "hooks": [{ "type": "command", "command": command }]
            }));
        } else {
            if let Some(handler) = items
                .iter_mut()
                .find(|item| is_ours(item, GlobalHookAgent::Agy))
            {
                handler["command"] = json!(command);
                continue;
            }
            items.push(json!({ "type": "command", "command": command }));
        }
    }
    Ok(out)
}

/// Every lifecycle event key Antigravity's `hooks.json` knows. Used during `--remove` validation
/// so malformed event entries are refused while non-event metadata keys (such as `enabled` or
/// `description`) on user hooks are left alone.
const AGY_ALL_EVENTS: [&str; 6] = [
    "SessionStart",
    "PreInvocation",
    "PostInvocation",
    "PreToolUse",
    "PostToolUse",
    "Stop",
];

fn remove_agy_hooks(settings: &Value) -> Result<(Value, usize), String> {
    let root = validate_agy_root(settings)?;
    for (name, entry) in root {
        let Some(entry) = entry.as_object() else {
            continue;
        };
        for (key, value) in entry {
            if AGY_ALL_EVENTS.contains(&key.as_str()) && !value.is_array() {
                return Err(agy_shape_err(&format!("\"{name}.{key}\" is not an array")));
            }
        }
    }
    let mut out = settings.clone();
    let mut removed = 0;
    let mut emptied_hooks = Vec::new();
    let root = out.as_object_mut().expect("checked above");
    for (name, entry) in root.iter_mut() {
        let Some(entry) = entry.as_object_mut() else {
            continue;
        };
        let mut hook_removed = 0;
        let mut emptied_events = Vec::new();
        for (event, value) in entry.iter_mut() {
            let Some(items) = value.as_array_mut() else {
                continue;
            };
            let mut here = 0;
            items.retain_mut(|item| {
                if is_ours(item, GlobalHookAgent::Agy) {
                    here += 1;
                    return false;
                }
                let Some(handlers) = item.get_mut("hooks").and_then(Value::as_array_mut) else {
                    return true;
                };
                let had = handlers.len();
                handlers.retain(|handler| !is_ours(handler, GlobalHookAgent::Agy));
                here += had - handlers.len();
                !(handlers.is_empty() && had > 0)
            });
            if here > 0 && items.is_empty() {
                emptied_events.push(event.clone());
            }
            hook_removed += here;
        }
        for event in emptied_events {
            entry.remove(&event);
        }
        if hook_removed > 0 && entry.keys().all(|k| k == "enabled") {
            emptied_hooks.push(name.clone());
        }
        removed += hook_removed;
    }
    for name in emptied_hooks {
        root.remove(&name);
    }
    Ok((out, removed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use GlobalHookAgent::{Claude, Codex};

    #[test]
    fn every_event_has_one_entry_and_only_the_tool_events_have_a_matcher() {
        let settings = claude_settings("cmd");
        let hooks = settings["hooks"].as_object().unwrap();
        assert_eq!(hooks.len(), CLAUDE_EVENTS.len());
        for (event, matcher) in CLAUDE_EVENTS {
            let entries = hooks[*event].as_array().unwrap();
            assert_eq!(entries.len(), 1, "{event}");
            assert_eq!(
                entries[0].get("matcher").and_then(Value::as_str),
                *matcher,
                "{event}"
            );
            let commands = entries[0]["hooks"].as_array().unwrap();
            assert_eq!(commands.len(), 1, "{event}");
            assert_eq!(commands[0], json!({ "type": "command", "command": "cmd" }));
        }
        let with_matcher: Vec<_> = CLAUDE_EVENTS
            .iter()
            .filter(|(_, m)| m.is_some())
            .map(|(e, _)| *e)
            .collect();
        assert_eq!(
            with_matcher,
            ["PostToolUse", "PostToolUseFailure", "PermissionRequest"]
        );
        assert!(!settings.to_string().contains("async"));
    }

    #[test]
    fn the_binary_is_read_back_out_of_the_command() {
        for exe in [
            "/usr/local/bin/adj",
            "/Users/some one/bin/adj",
            "/it's/here/adj",
            "/a'b c'/adj",
            "/=odd/adj",
        ] {
            let settings = claude_settings(&claude_hook_command(exe));
            assert_eq!(binary_of(&settings).as_deref(), Some(exe));
        }
        assert_eq!(binary_of(&json!({})), None);
        assert_eq!(binary_of(&claude_settings("something else")), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_command_runs_the_binary_and_exits_zero_even_when_it_is_gone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("with space").join("adj");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        let ran = dir.path().join("ran");
        std::fs::write(
            &exe,
            format!("#!/bin/sh\necho \"$@\" > '{}'\nexit 2\n", ran.display()),
        )
        .unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let command = claude_hook_command(exe.to_str().unwrap());
        let status = std::process::Command::new("sh")
            .args(["-c", &command])
            .status()
            .unwrap();
        // The stub exits 2, which Claude Code would read as "block"; the guard turns it to 0.
        assert!(status.success());
        assert_eq!(std::fs::read_to_string(&ran).unwrap().trim(), "hook claude");

        std::fs::remove_file(&exe).unwrap();
        let status = std::process::Command::new("sh")
            .args(["-c", &command])
            .status()
            .unwrap();
        assert!(status.success());
    }

    const ODD_PATHS: [&str; 5] = [
        "/usr/local/bin/adj",
        "/Users/some one/bin/adj",
        "/it's/here/adj",
        "/a'b c'/adj",
        "/=odd/adj",
    ];

    fn user_settings() -> Value {
        json!({
            "permissions": { "allow": ["Bash(ls)"] },
            "env": { "A": "1" },
            "statusLine": { "type": "command", "command": "echo hi" },
            "hooks": {
                "Stop": [{ "hooks": [{ "type": "command", "command": "say done" }] }],
                "PostToolUse": [{
                    "matcher": "Edit",
                    "hooks": [{ "type": "command", "command": "fmt" }]
                }],
                "PreToolUse": [{ "hooks": [{ "type": "command", "command": "guard" }] }]
            }
        })
    }

    #[test]
    fn the_global_command_is_the_injected_one_with_the_flag_and_names_the_same_binary() {
        for exe in ODD_PATHS {
            let injected = claude_hook_command(exe);
            let global = global_hook_command(exe, Claude);
            assert_eq!(
                global,
                injected.replace(" hook claude ||", " hook claude --global ||")
            );
            assert_eq!(binary_of(&claude_settings(&global)).as_deref(), Some(exe));
        }
    }

    #[test]
    fn the_table_has_the_events_the_tests_count_on() {
        // tests/setup.rs counts entries as this many; change both together.
        assert_eq!(CLAUDE_EVENTS.len(), 11);
    }

    #[test]
    fn our_commands_are_recognised_by_word_whatever_the_path() {
        for exe in ODD_PATHS {
            assert!(
                is_global_hook_command(&global_hook_command(exe, Claude), Claude),
                "{exe}"
            );
        }
        assert!(is_global_hook_command("adj hook claude --global", Claude));
        assert!(!is_global_hook_command(
            "echo x; adj hook claude --global",
            Claude
        ));
        assert!(!is_global_hook_command(
            "echo adj hook claude --global",
            Claude
        ));
        assert!(!is_global_hook_command(
            "[ ! -x a ] || b hook claude --global || true",
            Claude
        ));
        assert!(is_global_hook_command(
            "/x/adj hook claude --global || true",
            Claude
        ));
        for other in [
            claude_hook_command("/usr/local/bin/adj"),
            "adj hook claude --status-line".to_string(),
            "adj hook claude --global-x".to_string(),
            "adj hook claude --global --other".to_string(),
            "echo hook claude".to_string(),
            "hook claude --global".to_string(),
            "'/unbalanced hook claude --global".to_string(),
            "adj hook claude --global && rm -rf x".to_string(),
            String::new(),
        ] {
            assert!(!is_global_hook_command(&other, Claude), "{other}");
        }
    }

    #[test]
    fn adding_to_nothing_gives_exactly_the_injected_table() {
        let command = global_hook_command("/bin/adj", Claude);
        assert_eq!(
            add_global_hooks(&json!({}), &command, Claude).unwrap(),
            claude_settings(&command)
        );
    }

    #[test]
    fn adding_keeps_the_users_hooks_and_keys_and_appends_ours_as_separate_groups() {
        let command = global_hook_command("/bin/adj", Claude);
        let before = user_settings();
        let after = add_global_hooks(&before, &command, Claude).unwrap();
        assert_eq!(after["permissions"], before["permissions"]);
        assert_eq!(after["env"], before["env"]);
        assert_eq!(after["statusLine"], before["statusLine"]);
        assert_eq!(after["hooks"]["PreToolUse"], before["hooks"]["PreToolUse"]);
        let stop = after["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(stop[0], before["hooks"]["Stop"][0]);
        assert_eq!(stop.len(), 2);
        assert_eq!(stop[1]["hooks"][0]["command"], json!(command));
        let post = after["hooks"]["PostToolUse"].as_array().unwrap();
        assert_eq!(post[0], before["hooks"]["PostToolUse"][0]);
        assert_eq!(post[1]["matcher"], "*");
        assert_eq!(count_global_hooks(&after, Claude), CLAUDE_EVENTS.len());
        assert_eq!(count_global_hooks(&before, Claude), 0);
    }

    #[test]
    fn adding_twice_changes_nothing() {
        let command = global_hook_command("/bin/adj", Claude);
        let once = add_global_hooks(&user_settings(), &command, Claude).unwrap();
        assert_eq!(add_global_hooks(&once, &command, Claude).unwrap(), once);
    }

    #[test]
    fn a_moved_binary_is_rewritten_in_place_and_the_users_groups_are_untouched() {
        let old = global_hook_command("/gone/a b/adj", Claude);
        let new = global_hook_command("/bin/adj", Claude);
        let first = add_global_hooks(&user_settings(), &old, Claude).unwrap();
        let again = add_global_hooks(&first, &new, Claude).unwrap();
        assert_eq!(count_global_hooks(&again, Claude), CLAUDE_EVENTS.len());
        assert!(!again.to_string().contains("/gone/"));
        let expected = add_global_hooks(&user_settings(), &new, Claude).unwrap();
        assert_eq!(again, expected);
    }

    #[test]
    fn removing_takes_only_ours_even_from_a_group_shared_with_a_user_handler() {
        let injected = claude_hook_command("/bin/adj");
        let mut settings = user_settings();
        settings["hooks"]["Stop"][0]["hooks"]
            .as_array_mut()
            .unwrap()
            .extend([
                json!({ "type": "command", "command": global_hook_command("/x y/adj", Claude) }),
                json!({ "type": "command", "command": injected }),
            ]);
        let with_ours =
            add_global_hooks(&settings, &global_hook_command("/bin/adj", Claude), Claude).unwrap();
        let (after, removed) = remove_global_hooks(&with_ours, Claude).unwrap();
        assert_eq!(removed, CLAUDE_EVENTS.len());
        let mut kept = settings.clone();
        kept["hooks"]["Stop"][0]["hooks"]
            .as_array_mut()
            .unwrap()
            .remove(1);
        assert_eq!(after, kept);
        assert_eq!(count_global_hooks(&after, Claude), 0);
        let (same, none) = remove_global_hooks(&after, Claude).unwrap();
        assert_eq!((same, none), (after, 0));
    }

    #[test]
    fn removing_from_what_adding_made_leaves_an_empty_hooks_table() {
        let added =
            add_global_hooks(&json!({}), &global_hook_command("/bin/adj", Claude), Claude).unwrap();
        assert_eq!(
            remove_global_hooks(&added, Claude).unwrap(),
            (json!({ "hooks": {} }), CLAUDE_EVENTS.len())
        );
    }

    #[test]
    fn an_unexpected_shape_is_refused_by_both() {
        let command = global_hook_command("/bin/adj", Claude);
        for bad in [
            json!([]),
            json!("text"),
            json!({ "hooks": [] }),
            json!({ "hooks": null }),
            json!({ "hooks": { "Stop": {} } }),
        ] {
            assert!(add_global_hooks(&bad, &command, Claude).is_err(), "{bad}");
            assert!(remove_global_hooks(&bad, Claude).is_err(), "{bad}");
        }
        // An event adjutant does not use is only a problem for removing.
        let odd = json!({ "hooks": { "PreToolUse": "x" } });
        assert!(add_global_hooks(&odd, &command, Claude).is_ok());
        assert!(remove_global_hooks(&odd, Claude).is_err());
    }

    #[test]
    fn the_codex_table_has_nine_events_and_only_tool_and_permission_ones_have_a_matcher() {
        assert_eq!(CODEX_EVENTS.len(), 9);
        let with_matcher: Vec<_> = CODEX_EVENTS
            .iter()
            .filter(|(_, m)| m.is_some())
            .map(|(e, _)| *e)
            .collect();
        assert_eq!(with_matcher, ["PostToolUse", "PermissionRequest"]);
        assert!(CODEX_EVENTS.iter().any(|(e, _)| *e == "Interrupt"));
    }

    #[test]
    fn the_command_names_the_agent_and_each_agent_only_recognises_its_own() {
        let claude = global_hook_command("/bin/adj", Claude);
        let codex = global_hook_command("/bin/adj", Codex);
        assert_eq!(
            claude,
            "[ ! -x /bin/adj ] || /bin/adj hook claude --global || true"
        );
        assert_eq!(
            codex,
            "[ ! -x /bin/adj ] || /bin/adj hook codex --global || true"
        );
        assert!(is_global_hook_command(&codex, Codex));
        assert!(!is_global_hook_command(&codex, Claude));
        assert!(!is_global_hook_command(&claude, Codex));
        assert!(is_global_hook_command("adj hook codex --global", Codex));
    }

    #[test]
    fn codex_hooks_are_added_removed_and_left_alone_the_second_time() {
        let command = global_hook_command("/bin/adj", Codex);
        let before = user_settings();
        let once = add_global_hooks(&before, &command, Codex).unwrap();
        assert_eq!(count_global_hooks(&once, Codex), CODEX_EVENTS.len());
        assert_eq!(count_global_hooks(&once, Claude), 0);
        assert_eq!(once["hooks"]["PreToolUse"], before["hooks"]["PreToolUse"]);
        assert_eq!(once["hooks"]["PermissionRequest"][0]["matcher"], "*");
        assert!(once["hooks"]["Interrupt"][0].get("matcher").is_none());
        assert_eq!(add_global_hooks(&once, &command, Codex).unwrap(), once);
        assert_eq!(
            remove_global_hooks(&once, Codex).unwrap(),
            (before, CODEX_EVENTS.len())
        );
    }

    #[test]
    fn a_moved_binary_is_rewritten_in_place_for_codex_too() {
        let old = global_hook_command("/gone/a b/adj", Codex);
        let new = global_hook_command("/bin/adj", Codex);
        let first = add_global_hooks(&user_settings(), &old, Codex).unwrap();
        let again = add_global_hooks(&first, &new, Codex).unwrap();
        assert!(!again.to_string().contains("/gone/"));
        assert_eq!(
            again,
            add_global_hooks(&user_settings(), &new, Codex).unwrap()
        );
    }

    #[test]
    fn removing_one_agents_entries_keeps_the_other_agents() {
        let claude = global_hook_command("/bin/adj", Claude);
        let codex = global_hook_command("/bin/adj", Codex);
        let both = add_global_hooks(&user_settings(), &claude, Claude).unwrap();
        let both = add_global_hooks(&both, &codex, Codex).unwrap();
        let (without_codex, removed) = remove_global_hooks(&both, Codex).unwrap();
        assert_eq!(removed, CODEX_EVENTS.len());
        assert_eq!(
            count_global_hooks(&without_codex, Claude),
            CLAUDE_EVENTS.len()
        );
        assert_eq!(
            without_codex,
            add_global_hooks(&user_settings(), &claude, Claude).unwrap()
        );
        let (without_claude, removed) = remove_global_hooks(&both, Claude).unwrap();
        assert_eq!(removed, CLAUDE_EVENTS.len());
        assert_eq!(
            count_global_hooks(&without_claude, Codex),
            CODEX_EVENTS.len()
        );
    }

    #[test]
    fn a_refused_shape_names_the_agent() {
        let err = add_global_hooks(&json!({ "hooks": [] }), "c", Codex).unwrap_err();
        assert!(err.contains("Codex"), "{err}");
    }

    #[test]
    fn only_codex_session_end_carries_a_timeout_and_an_old_entry_gains_it() {
        let command = global_hook_command("/bin/adj", Codex);
        let added = add_global_hooks(&json!({}), &command, Codex).unwrap();
        for (event, _) in CODEX_EVENTS {
            let timeout = added["hooks"][*event][0]["hooks"][0].get("timeout");
            match *event {
                "SessionEnd" => assert_eq!(timeout, Some(&json!(3))),
                _ => assert_eq!(timeout, None, "{event}"),
            }
        }
        let claude =
            add_global_hooks(&json!({}), &global_hook_command("/bin/adj", Claude), Claude).unwrap();
        assert!(!claude.to_string().contains("timeout"));

        // An entry written before the timeout existed is updated, not duplicated.
        let mut old = added.clone();
        old["hooks"]["SessionEnd"][0]["hooks"][0]
            .as_object_mut()
            .unwrap()
            .remove("timeout");
        assert_eq!(add_global_hooks(&old, &command, Codex).unwrap(), added);
        assert_eq!(count_global_hooks(&added, Codex), CODEX_EVENTS.len());
        assert_eq!(
            remove_global_hooks(&added, Codex).unwrap(),
            (json!({ "hooks": {} }), CODEX_EVENTS.len())
        );
    }

    #[test]
    fn the_agy_table_has_five_events_and_only_tool_events_are_grouped() {
        assert_eq!(AGY_EVENTS.len(), 5);
        let with_matcher: Vec<_> = AGY_EVENTS
            .iter()
            .filter(|(_, m)| m.is_some())
            .map(|(e, _)| *e)
            .collect();
        assert_eq!(with_matcher, ["PreToolUse", "PostToolUse"]);
    }

    #[test]
    fn agy_hooks_live_under_a_named_top_level_entry_and_keep_other_hooks_intact() {
        use GlobalHookAgent::Agy;
        let command = global_hook_command("/bin/adj", Agy);
        assert!(is_global_hook_command(&command, Agy));
        assert!(!is_global_hook_command(&command, Claude));
        assert!(!is_global_hook_command(&command, Codex));

        let existing = json!({
            "$schema": "https://example.invalid/hooks.schema.json",
            "other-tool": {
                "enabled": true,
                "description": "Custom lint hook",
                "PreInvocation": [{ "type": "command", "command": "echo hi" }],
                "PreToolUse": [{ "matcher": "ask_question", "hooks": [{ "type": "command", "command": "echo q" }] }]
            }
        });
        let added = add_global_hooks(&existing, &command, Agy).unwrap();
        assert_eq!(added["other-tool"], existing["other-tool"]);
        assert_eq!(added["$schema"], existing["$schema"]);
        assert_eq!(count_global_hooks(&added, Agy), AGY_EVENTS.len());
        // Flat events hold handler objects directly.
        assert_eq!(
            added[AGY_HOOK_NAME]["SessionStart"],
            json!([{ "type": "command", "command": command }])
        );
        assert_eq!(
            added[AGY_HOOK_NAME]["PreInvocation"],
            json!([{ "type": "command", "command": command }])
        );
        assert_eq!(
            added[AGY_HOOK_NAME]["Stop"],
            json!([{ "type": "command", "command": command }])
        );
        // Tool events hold matcher groups.
        assert_eq!(
            added[AGY_HOOK_NAME]["PreToolUse"],
            json!([{ "matcher": "*", "hooks": [{ "type": "command", "command": command }] }])
        );
        assert_eq!(
            added[AGY_HOOK_NAME]["PostToolUse"],
            json!([{ "matcher": "*", "hooks": [{ "type": "command", "command": command }] }])
        );
        // Idempotent on second run.
        assert_eq!(add_global_hooks(&added, &command, Agy).unwrap(), added);

        // Moved binary rewrites in place.
        let moved = global_hook_command("/opt/new/adj", Agy);
        let updated = add_global_hooks(&added, &moved, Agy).unwrap();
        assert_eq!(count_global_hooks(&updated, Agy), AGY_EVENTS.len());
        assert!(!updated.to_string().contains("/bin/adj"));

        // Removal takes only ours and drops the empty top-level entry.
        assert_eq!(
            remove_global_hooks(&updated, Agy).unwrap(),
            (existing, AGY_EVENTS.len())
        );
    }

    #[test]
    fn agy_refuses_malformed_shapes_and_leaves_user_handlers_inside_adjutant_entry() {
        use GlobalHookAgent::Agy;
        let command = global_hook_command("/bin/adj", Agy);
        for bad in [
            json!([]),
            json!("text"),
            json!({ "hooks": [] }),
            json!({ "adjutant": [] }),
            json!({ "adjutant": { "Stop": {} } }),
        ] {
            assert!(add_global_hooks(&bad, &command, Agy).is_err(), "{bad}");
            assert!(remove_global_hooks(&bad, Agy).is_err(), "{bad}");
        }
        let err = add_global_hooks(&json!({ "hooks": [] }), &command, Agy).unwrap_err();
        assert!(err.contains("Antigravity"), "{err}");

        // A user handler sitting inside the `adjutant` hook survives removal.
        let mut mixed = add_global_hooks(&json!({}), &command, Agy).unwrap();
        mixed[AGY_HOOK_NAME]["Stop"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "type": "command", "command": "say done" }));
        let (after, removed) = remove_global_hooks(&mixed, Agy).unwrap();
        assert_eq!(removed, AGY_EVENTS.len());
        assert_eq!(
            after,
            json!({ "adjutant": { "Stop": [{ "type": "command", "command": "say done" }] } })
        );
    }
}
