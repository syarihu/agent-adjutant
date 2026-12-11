use serde_json::{Value, json};

use super::{cwd_property, string_key, text_param};
use crate::transport::wording;

/// How long `launch` and `wait` block unless told otherwise: under the 60 seconds some clients give a tool call.
const DEFAULT_WAIT_SECONDS: u64 = 50;
const MAX_WAIT_SECONDS: u64 = 300;

pub(super) fn definition() -> Value {
    json!({
        "name": "adjutant_emulator",
        "description": "Whenever an Android emulator is needed to check a change, instead of starting one by hand. Actions: `ls` lists the emulators that run (id, adb serial, AVD) and the AVDs, with those being started or failed; `launch` starts an AVD (no window) and then waits like `wait`; `wait` waits for an AVD that is being started, here or by the board or `adj emulator`; `stop` asks a running emulator, named by its id from `ls`, to shut down. `launch` and `wait` BLOCK this session's adjutant calls for up to `timeoutSeconds` (default 50, at most 300) and answer with a `state`: `booted` (use `adb -s <serial>`), `running` (up, but it offers no control channel, so that Android has booted is not confirmed), `booting` (not yet: call `wait` again, the emulator is left running), `failed` (with the reason) or `not-started`. Stop only the emulators you started yourself.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["ls", "launch", "wait", "stop"],
                    "description": "The operation to perform: ls, launch, wait, or stop."
                },
                "avd": {
                    "type": "string",
                    "description": "For launch and wait: the AVD's name, as ls lists it."
                },
                "id": {
                    "type": "string",
                    "description": "For stop: the emulator's id, from ls."
                },
                "timeoutSeconds": {
                    "type": "integer",
                    "minimum": 0,
                    "maximum": MAX_WAIT_SECONDS,
                    "description": "For launch and wait: how long to block, in seconds (default 50, at most 300; 0 only looks at what is listed and does not ask the emulator). An answer of `booting` means call wait again."
                },
                "cwd": cwd_property(),
            },
            "required": ["action"],
        },
    })
}

/// The action and the seconds to wait, checked before anything is done.
fn checked(args: &Value) -> Result<(&'static str, u64), String> {
    for key in ["action", "avd", "id", "cwd"] {
        string_key(args, key)?;
    }
    let action = match args.get("action").and_then(Value::as_str) {
        Some("ls") => "ls",
        Some("launch") => "launch",
        Some("wait") => "wait",
        Some("stop") => "stop",
        Some(other) => {
            return Err(format!(
                "unknown action '{other}': must be one of ls, launch, wait, stop"
            ));
        }
        None => return Err("pass `action`: ls, launch, wait, or stop".to_string()),
    };
    let seconds = match args.get("timeoutSeconds") {
        None | Some(Value::Null) => DEFAULT_WAIT_SECONDS,
        Some(v) => match v.as_u64() {
            Some(n) if n <= MAX_WAIT_SECONDS => n,
            _ => {
                return Err(format!(
                    "`timeoutSeconds` must be a whole number of seconds, 0 to {MAX_WAIT_SECONDS}"
                ));
            }
        },
    };
    match action {
        "launch" | "wait" if text_param(args, "avd").is_none() => {
            Err("pass `avd`: the AVD's name from ls".to_string())
        }
        "stop" if text_param(args, "id").is_none() => {
            Err("pass `id`: the emulator's id from ls".to_string())
        }
        _ => Ok((action, seconds)),
    }
}

#[cfg(unix)]
pub(in crate::transport::mcp) fn call(args: &Value) -> Result<Value, String> {
    let (action, seconds) = checked(args)?;
    // The resident's state directory, which the board and `adj emulator` share the claims of.
    let env = crate::board::emulator::Env::here(super::cwd_param(args).as_deref());
    run(&env, action, args, std::time::Duration::from_secs(seconds))
}

#[cfg(unix)]
fn run(
    env: &crate::board::emulator::Env,
    action: &str,
    args: &Value,
    timeout: std::time::Duration,
) -> Result<Value, String> {
    use crate::board::emulator::{self, LAUNCHES};
    let avd = text_param(args, "avd").unwrap_or_default();
    match action {
        "ls" => {
            let overview = emulator::overview(env, &LAUNCHES)
                .map_err(|_| "cannot read the emulators or the AVDs".to_string())?;
            serde_json::to_value(&overview).map_err(|e| format!("cannot serialize: {e}"))
        }
        "launch" => {
            let started = emulator::launch(env, &LAUNCHES, avd)
                .map_err(|refused| wording::emulator_refused(&refused).to_string())?;
            waited(env, avd, timeout, Some(started))
        }
        "wait" => waited(env, avd, timeout, None),
        _ => {
            let outcome = emulator::stop(env, text_param(args, "id").unwrap_or_default());
            wording::emulator_stopped(&outcome)
                .map(|said| json!({ "state": "stopping", "note": said }))
                .map_err(str::to_string)
        }
    }
}

#[cfg(unix)]
fn waited(
    env: &crate::board::emulator::Env,
    avd: &str,
    timeout: std::time::Duration,
    started: Option<crate::board::emulator::Started>,
) -> Result<Value, String> {
    use crate::board::emulator::{self, LAUNCHES};
    // After a launch the wait follows that start; otherwise it takes the AVD's emulator, whoever started it.
    match started {
        Some(started) => {
            emulator::wait_for_start(env, &LAUNCHES, avd, started, timeout, emulator::POLL_EVERY)
        }
        None => emulator::wait(env, &LAUNCHES, avd, timeout, emulator::POLL_EVERY),
    }
    .map(|outcome| wording::emulator_wait_json(avd, &outcome))
    .map_err(|e| wording::emulator_wait_error(&e).to_string())
}

#[cfg(not(unix))]
pub(in crate::transport::mcp) fn call(args: &Value) -> Result<Value, String> {
    checked(args)?;
    Err(wording::EMULATOR_UNSUPPORTED.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arguments_are_checked_before_anything_is_started() {
        for (args, said) in [
            (json!({}), "pass `action`"),
            (json!({ "action": 1 }), "`action` must be a string"),
            (json!({ "action": "reboot" }), "unknown action 'reboot'"),
            (json!({ "action": "launch" }), "pass `avd`"),
            (json!({ "action": "wait", "avd": "  " }), "pass `avd`"),
            (json!({ "action": "stop" }), "pass `id`"),
            (
                json!({ "action": "wait", "avd": "A", "timeoutSeconds": 301 }),
                "`timeoutSeconds`",
            ),
            (
                json!({ "action": "wait", "avd": "A", "timeoutSeconds": -1 }),
                "`timeoutSeconds`",
            ),
            (
                json!({ "action": "wait", "avd": "A", "timeoutSeconds": "5" }),
                "`timeoutSeconds`",
            ),
            (
                json!({ "action": "ls", "cwd": 1 }),
                "`cwd` must be a string",
            ),
        ] {
            let err = call(&args).unwrap_err();
            assert!(err.contains(said), "{args}: {err}");
        }
    }

    #[test]
    fn the_wait_is_fifty_seconds_unless_told_and_at_most_three_hundred() {
        assert_eq!(checked(&json!({ "action": "ls" })).unwrap().1, 50);
        let wait = |n: u64| checked(&json!({ "action": "wait", "avd": "A", "timeoutSeconds": n }));
        assert_eq!(wait(0).unwrap().1, 0);
        assert_eq!(wait(300).unwrap().1, 300);
        assert!(wait(301).is_err());
    }
}
