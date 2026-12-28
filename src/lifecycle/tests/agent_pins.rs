//! What each shape of configuration comes to today: command lines, what is recorded, refusals,
//! warnings and the resolved settings. The expected text is written out in full, so a change to
//! how agents are chosen cannot move an existing setup without a failure here.
//!
//! What differs from run to run (ids, temp paths) is replaced by a name in angle brackets.

use crate::kernel::config;
use crate::kernel::identity::RepoInfo;
use crate::kernel::runner;
use crate::lifecycle::Hooks;
use crate::lifecycle::hub::{self, HubRequest, HubStart};
use crate::lifecycle::worker::{self, WorkerRequest};
use crate::registry::{self, StartedOn};
use std::fmt::Write as _;
use std::path::Path;

fn hooks_text(hooks: &Hooks) -> String {
    match hooks {
        Hooks::NotWanted => "none".to_string(),
        Hooks::Injected(_) => "injected".to_string(),
        Hooks::Skipped(why) => format!("skipped: {why}"),
    }
}

/// `text` with the launch id a Codex prompt is marked with replaced.
fn without_launch_id(text: &str) -> String {
    const PREFIX: &str = "[adjutant-launch ";
    match text.split_once(PREFIX) {
        Some((head, tail)) => {
            let (_, rest) = tail.split_once(']').expect("the marker is closed");
            format!("{head}{PREFIX}<launch>]{}", without_launch_id(rest))
        }
        None => text.to_string(),
    }
}

fn scrub(mut text: String, names: &[(String, &str)]) -> String {
    for (from, to) in names {
        if !from.is_empty() {
            text = text.replace(from, to);
        }
    }
    without_launch_id(&text)
}

fn worker_plan(out: &mut String, label: &str, wt: &Path, resume: bool, model: Option<&str>) {
    let request = WorkerRequest {
        repo: Some("acme/widget".to_string()),
        hub: None,
        worktree: Some(wt.to_string_lossy().to_string()),
        title: Some("WID-1".to_string()),
        task: None,
        prompt: None,
        resume,
        model: model.map(str::to_string),
        agent: None,
        agent_from_record: false,
    };
    match worker::plan_launch(&request) {
        Ok(worker::Planned::Launch(launch)) => {
            let mut names = vec![];
            if let Some(id) = &launch.fresh_session {
                names.push((id.clone(), "<sid>"));
            }
            if let Some(path) = launch.hooks.path() {
                names.push((path.to_string_lossy().to_string(), "<hooks>"));
            }
            names.push((wt.to_string_lossy().to_string(), "<wt>"));
            let line = format!(
                "[{label}]\ncommand: {}\nagent: {}\nrunner: {}\nrecords: {}\nhooks: {}\nmodel: {:?}\nnote: {:?}\n",
                launch.command,
                launch.started_on.agent,
                launch.started_on.runner,
                launch.fresh_session.is_some(),
                hooks_text(&launch.hooks),
                launch.model,
                launch.model_note,
            );
            out.push_str(&scrub(line, &names));
        }
        Ok(worker::Planned::Running { .. }) => panic!("nothing runs in {label}"),
        Err(why) => writeln!(out, "[{label}]\nrefused: {why}").unwrap(),
    }
}

fn hub_ctx() -> registry::Context {
    registry::context_of(RepoInfo {
        main: "/tmp/acme-widget".to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    })
    .unwrap()
}

fn hub_plan(out: &mut String, label: &str, ctx: &registry::Context, start: HubStart) {
    let request = HubRequest {
        start,
        dashboard: None,
        extra: Vec::new(),
    };
    match hub::plan_launch(ctx, &request) {
        Ok(hub::Planned::Launch(launch)) => {
            let mut names = vec![];
            if launch.resumed.is_none() {
                names.push((launch.session.clone(), "<sid>"));
            }
            if let Some(path) = launch.hooks.path() {
                names.push((path.to_string_lossy().to_string(), "<hooks>"));
            }
            let auto = match launch.auto {
                Some(hub::AutoResume::Resuming { .. }) => "resuming".to_string(),
                Some(hub::AutoResume::Skipped(skip)) => format!("skipped {skip:?}"),
                None => "none".to_string(),
            };
            let line = format!(
                "[{label}]\ncommand: {}\nagent: {}\nrunner: {}\nrecords: {}\nresumed: {}\nauto: {auto}\nhooks: {}\n",
                launch.command,
                launch.started_on.agent,
                launch.started_on.runner,
                launch.records,
                launch.resumed.is_some(),
                hooks_text(&launch.hooks),
            );
            out.push_str(&scrub(line, &names));
        }
        Ok(hub::Planned::Running(_)) => panic!("no hub runs in {label}"),
        Err(why) => writeln!(out, "[{label}]\nrefused: {why}").unwrap(),
    }
}

fn started<T>(out: &mut String, label: &str, result: Result<T, String>) {
    match result {
        Ok(_) => writeln!(out, "[{label}]\nok").unwrap(),
        Err(why) => writeln!(out, "[{label}]\nrefused: {why}").unwrap(),
    }
}

/// The settings `adj config` prints, without the keys that come from the environment or that a
/// later version may add.
fn settings_text(settings: &config::Settings) -> String {
    let mut value = serde_json::to_value(settings).unwrap();
    let map = value.as_object_mut().unwrap();
    map.remove("agents");
    // Set from the environment when a test runs inside tmux.
    if let Some(terminal) = map.get_mut("terminal").and_then(|t| t.as_object_mut()) {
        terminal.remove("session");
        terminal.remove("socket");
    }
    value.to_string()
}

/// Everything the configuration `config` comes to, for a worker and a hub.
fn transcript(config: &str) -> String {
    let sandbox = crate::testing::Sandbox::new(config);
    let resolved = config::resolve_config("acme/widget").unwrap();
    let settings = &resolved.settings;
    let mut out = String::new();
    writeln!(out, "settings: {}", settings_text(settings)).unwrap();
    for warning in &resolved.warnings {
        // The sandbox's own terminal preset, warned about everywhere but on macOS.
        if warning.starts_with("terminal.preset") {
            continue;
        }
        writeln!(out, "warning: {warning}").unwrap();
    }

    let dir = tempfile::tempdir().unwrap();
    let wt = dir.path();
    worker_plan(&mut out, "worker start", wt, false, None);
    worker_plan(&mut out, "worker start, model", wt, false, Some("opus"));
    let ctx = hub_ctx();
    let request = |model: &str| worker::StartRequest {
        hand_over: None,
        worktree: sandbox.state().join("fresh").to_string_lossy().to_string(),
        title: "T".to_string(),
        task: None,
        prompt: None,
        repo: None,
        model: Some(model.to_string()),
        agent: None,
        agent_from_record: false,
    };
    std::fs::create_dir_all(sandbox.state().join("fresh")).unwrap();
    started(
        &mut out,
        "work --model",
        worker::start(&ctx, &request("opus"), true),
    );

    let worker_started = StartedOn::from_runner(
        settings
            .agent_runner
            .as_deref()
            .unwrap_or(runner::DEFAULT_AGENT_RUNNER),
    );
    let save = |model: Option<&str>| {
        registry::save_worker_session(
            wt,
            "WID-1",
            None,
            None,
            "sid-saved",
            model,
            Some(&worker_started),
        )
        .unwrap();
    };
    save(None);
    worker_plan(&mut out, "worker resume", wt, true, None);
    worker_plan(&mut out, "worker resume, model", wt, true, Some("opus"));
    save(Some("sonnet"));
    worker_plan(&mut out, "worker resume, saved model", wt, true, None);
    let resume = |model: Option<&str>| {
        worker::resume_worker(
            &ctx,
            None,
            None,
            &wt.to_string_lossy(),
            "T",
            None,
            true,
            model,
            None,
        )
    };
    started(&mut out, "resume", resume(None));
    started(&mut out, "resume --model", resume(Some("opus")));

    hub_plan(&mut out, "hub start", &ctx, HubStart::New);
    hub_plan(
        &mut out,
        "hub resume, nothing saved",
        &ctx,
        HubStart::Resume,
    );
    let hub_started = StartedOn::from_runner(
        settings
            .hub_runner
            .as_deref()
            .unwrap_or(runner::DEFAULT_HUB_RUNNER),
    );
    registry::save_hub_session(
        &ctx.state,
        &ctx.repo.slug,
        &ctx.repo.nwo,
        None,
        &ctx.repo.hub_name,
        "sid-hub",
        Some(&hub_started),
    )
    .unwrap();
    registry::touch_hub_session(&ctx.state, &ctx.repo.slug, "sid-hub").unwrap();
    hub_plan(&mut out, "hub resume", &ctx, HubStart::Resume);
    hub_plan(&mut out, "hub auto", &ctx, HubStart::Auto);
    started(&mut out, "hub restart check", hub::hub_resume_check(&ctx));
    out
}

/// Invented text with everything a shell or a scanner could trip on.
const LONG: &str = r#"claude --append-system-prompt \"it's a `note`, {with} braces and {prompt-like} words --settings and --model in it\""#;

fn config(keys: &str) -> String {
    format!(r#"{{"repos": {{}}, "defaults": {{{keys}}}}}"#)
}

fn check(config: &str, expected: &str) {
    let actual = transcript(config);
    assert_eq!(actual, expected, "\n----- actual -----\n{actual}");
}

#[test]
fn nothing_configured() {
    check(r#"{"repos": {}}"#, NOTHING);
}

#[test]
fn agent_runner_alone() {
    check(
        &config(r#""agentRunner": "claude --add-dir /tmp/extra {prompt}""#),
        RUNNER_ALONE,
    );
}

#[test]
fn a_resume_runner_a_model_and_a_long_argument() {
    check(
        &config(&format!(
            r#""agentRunner": "{LONG} --session-id {{sessionId}} --model {{model}} {{prompt}}",
               "agentResumeRunner": "{LONG} --resume {{sessionId}} --model {{model}} {{prompt}}""#
        )),
        LONG_ARGUMENT,
    );
}

#[test]
fn a_wrapper_resume_runner_alone() {
    check(
        &config(r#""agentResumeRunner": "my-wrap --resume {sessionId}""#),
        WRAPPER_RESUME,
    );
}

#[test]
fn codex_without_a_resume_runner() {
    check(
        &config(r#""agentRunner": "codex {prompt}", "hubRunner": "codex {prompt}""#),
        CODEX_NO_RESUME,
    );
}

#[test]
fn another_tool() {
    check(
        &config(
            r#""agentRunner": "mytool run {prompt}", "hubRunner": "mytool hub {name} {prompt}""#,
        ),
        MYTOOL,
    );
}

#[test]
fn literal_args_and_hub_model_placeholders() {
    check(
        &config(
            r#""agentRunner": "claude {args} --session-id {sessionId} {prompt}",
               "agentResumeRunner": "claude {args} --resume {sessionId} {prompt}",
               "hubRunner": "claude -n {name} {args} --model {model} --session-id {sessionId} {prompt}",
               "hubResumeRunner": "claude -n {name} {args} --model {model} --resume {sessionId} {prompt}""#,
        ),
        LITERALS,
    );
}

#[test]
fn a_repository_over_defaults() {
    check(
        r#"{"repos": {"acme/widget": {"agentRunner": "claude --add-dir /tmp/repo {prompt}",
                                      "hubRunner": "claude -n {name} --session-id {sessionId} {prompt}"}},
            "defaults": {"agentRunner": "mytool {prompt}", "hubResumeRunner": "claude -n {name} --resume {sessionId} {prompt}"}}"#,
        REPOSITORY_OVER_DEFAULTS,
    );
}

#[test]
fn a_runner_with_its_own_settings_gets_no_hooks_file() {
    check(
        &config(
            r#""agentRunner": "claude --settings mine.json --session-id {sessionId} {prompt}",
               "hubRunner": "claude -n {name} --settings mine.json --session-id {sessionId} {prompt}""#,
        ),
        OWN_SETTINGS,
    );
}

const NOTHING: &str = r##"settings: {"hubAutoResumeHours":3.0,"hubServe":true,"hubWake":"(built-in)","julesKey":"(built-in)","notification":"true","readerIdleMinutes":60.0,"startupDashboard":true,"stuckAfterMinutes":120.0,"terminal":{"close":"(built-in)","preset":"iterm2","title":"(built-in)"},"workerWake":"(built-in)"}
[worker start]
command: claude --session-id <sid> --permission-mode auto --settings <hooks> 'Read .claude/task-brief.md and start working as it says.'
agent: claude
runner: claude --session-id {sessionId} --permission-mode auto {settings} {prompt}
records: true
hooks: injected
model: None
note: None
[worker start, model]
command: claude --model opus --session-id <sid> --permission-mode auto --settings <hooks> 'Read .claude/task-brief.md and start working as it says.'
agent: claude
runner: claude --session-id {sessionId} --permission-mode auto {settings} {prompt}
records: true
hooks: injected
model: Some("opus")
note: None
[work --model]
ok
[worker resume]
command: claude --resume sid-saved --permission-mode auto --settings <hooks> 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude --resume {sessionId} --permission-mode auto {settings} {prompt}
records: false
hooks: injected
model: None
note: None
[worker resume, model]
command: claude --model opus --resume sid-saved --permission-mode auto --settings <hooks> 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude --resume {sessionId} --permission-mode auto {settings} {prompt}
records: false
hooks: injected
model: Some("opus")
note: None
[worker resume, saved model]
command: claude --model sonnet --resume sid-saved --permission-mode auto --settings <hooks> 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude --resume {sessionId} --permission-mode auto {settings} {prompt}
records: false
hooks: injected
model: Some("sonnet")
note: None
[resume]
ok
[resume --model]
ok
[hub start]
command: env ADJUTANT_HUB_SESSION=acme-widget/<sid> ADJUTANT_HUB_SERVE=acme-widget claude -n adjutant-acme-widget --session-id <sid> --permission-mode auto --settings <hooks> 'Fetch the core of the adj-hub procedure with adjutant_skill name=adj-hub (or `adj skill adj-hub` if that is not available), start the resident hub as it says, and fetch each section its index names when its trigger comes.'
agent: claude
runner: claude -n {name} --session-id {sessionId} --permission-mode auto {settings} {prompt}
records: true
resumed: false
auto: none
hooks: injected
[hub resume, nothing saved]
refused: adjutant-acme-widget has no saved session to resume. No hub of acme/widget has one.
A session is saved when a hub is started by a runner that takes {sessionId} (the built-in one does). Start a new one with `adj hub`.
[hub resume]
command: env ADJUTANT_HUB_SESSION=acme-widget/sid-hub ADJUTANT_HUB_SERVE=acme-widget claude -n adjutant-acme-widget --resume sid-hub --permission-mode auto --settings <hooks> 'The session has been resumed. First read the core again (adjutant_skill name=adj-hub, or `adj skill adj-hub`) since the conversation may have been compacted, then check the inbox with adjutant_pending, sort out anything waiting as on startup, and then go back to waiting.'
agent: claude
runner: claude -n {name} --resume {sessionId} --permission-mode auto {settings} {prompt}
records: true
resumed: true
auto: none
hooks: injected
[hub auto]
command: env ADJUTANT_HUB_SESSION=acme-widget/sid-hub ADJUTANT_HUB_SERVE=acme-widget claude -n adjutant-acme-widget --resume sid-hub --permission-mode auto --settings <hooks> 'The session has been resumed. First read the core again (adjutant_skill name=adj-hub, or `adj skill adj-hub`) since the conversation may have been compacted, then check the inbox with adjutant_pending, sort out anything waiting as on startup, and then go back to waiting.'
agent: claude
runner: claude -n {name} --resume {sessionId} --permission-mode auto {settings} {prompt}
records: true
resumed: true
auto: resuming
hooks: injected
[hub restart check]
ok
"##;
const RUNNER_ALONE: &str = r##"settings: {"agentRunner":"claude --add-dir /tmp/extra {prompt}","hubAutoResumeHours":3.0,"hubServe":true,"hubWake":"(built-in)","julesKey":"(built-in)","notification":"true","readerIdleMinutes":60.0,"startupDashboard":true,"stuckAfterMinutes":120.0,"terminal":{"close":"(built-in)","preset":"iterm2","title":"(built-in)"},"workerWake":"(built-in)"}
[worker start]
command: claude --settings <hooks> --add-dir /tmp/extra 'Read .claude/task-brief.md and start working as it says.'
agent: claude
runner: claude --add-dir /tmp/extra {prompt}
records: false
hooks: injected
model: None
note: None
[worker start, model]
command: claude --model opus --settings <hooks> --add-dir /tmp/extra 'Read .claude/task-brief.md and start working as it says.'
agent: claude
runner: claude --add-dir /tmp/extra {prompt}
records: false
hooks: injected
model: Some("opus")
note: None
[work --model]
ok
[worker resume]
command: claude --resume sid-saved --permission-mode auto --settings <hooks> 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude --resume {sessionId} --permission-mode auto {settings} {prompt}
records: false
hooks: injected
model: None
note: None
[worker resume, model]
command: claude --model opus --resume sid-saved --permission-mode auto --settings <hooks> 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude --resume {sessionId} --permission-mode auto {settings} {prompt}
records: false
hooks: injected
model: Some("opus")
note: None
[worker resume, saved model]
command: claude --model sonnet --resume sid-saved --permission-mode auto --settings <hooks> 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude --resume {sessionId} --permission-mode auto {settings} {prompt}
records: false
hooks: injected
model: Some("sonnet")
note: None
[resume]
ok
[resume --model]
ok
[hub start]
command: env ADJUTANT_HUB_SESSION=acme-widget/<sid> ADJUTANT_HUB_SERVE=acme-widget claude -n adjutant-acme-widget --session-id <sid> --permission-mode auto --settings <hooks> 'Fetch the core of the adj-hub procedure with adjutant_skill name=adj-hub (or `adj skill adj-hub` if that is not available), start the resident hub as it says, and fetch each section its index names when its trigger comes.'
agent: claude
runner: claude -n {name} --session-id {sessionId} --permission-mode auto {settings} {prompt}
records: true
resumed: false
auto: none
hooks: injected
[hub resume, nothing saved]
refused: adjutant-acme-widget has no saved session to resume. No hub of acme/widget has one.
A session is saved when a hub is started by a runner that takes {sessionId} (the built-in one does). Start a new one with `adj hub`.
[hub resume]
command: env ADJUTANT_HUB_SESSION=acme-widget/sid-hub ADJUTANT_HUB_SERVE=acme-widget claude -n adjutant-acme-widget --resume sid-hub --permission-mode auto --settings <hooks> 'The session has been resumed. First read the core again (adjutant_skill name=adj-hub, or `adj skill adj-hub`) since the conversation may have been compacted, then check the inbox with adjutant_pending, sort out anything waiting as on startup, and then go back to waiting.'
agent: claude
runner: claude -n {name} --resume {sessionId} --permission-mode auto {settings} {prompt}
records: true
resumed: true
auto: none
hooks: injected
[hub auto]
command: env ADJUTANT_HUB_SESSION=acme-widget/sid-hub ADJUTANT_HUB_SERVE=acme-widget claude -n adjutant-acme-widget --resume sid-hub --permission-mode auto --settings <hooks> 'The session has been resumed. First read the core again (adjutant_skill name=adj-hub, or `adj skill adj-hub`) since the conversation may have been compacted, then check the inbox with adjutant_pending, sort out anything waiting as on startup, and then go back to waiting.'
agent: claude
runner: claude -n {name} --resume {sessionId} --permission-mode auto {settings} {prompt}
records: true
resumed: true
auto: resuming
hooks: injected
[hub restart check]
ok
"##;
const LONG_ARGUMENT: &str = r##"settings: {"agentResumeRunner":"claude --append-system-prompt \"it's a `note`, {with} braces and {prompt-like} words --settings and --model in it\" --resume {sessionId} --model {model} {prompt}","agentRunner":"claude --append-system-prompt \"it's a `note`, {with} braces and {prompt-like} words --settings and --model in it\" --session-id {sessionId} --model {model} {prompt}","hubAutoResumeHours":3.0,"hubServe":true,"hubWake":"(built-in)","julesKey":"(built-in)","notification":"true","readerIdleMinutes":60.0,"startupDashboard":true,"stuckAfterMinutes":120.0,"terminal":{"close":"(built-in)","preset":"iterm2","title":"(built-in)"},"workerWake":"(built-in)"}
[worker start]
command: claude --append-system-prompt "it's a `note`, {with} braces and {prompt-like} words --settings and --model in it" --session-id <sid> 'Read .claude/task-brief.md and start working as it says.'
agent: claude
runner: claude --append-system-prompt "it's a `note`, {with} braces and {prompt-like} words --settings and --model in it" --session-id {sessionId} --model {model} {prompt}
records: true
hooks: none
model: None
note: None
[worker start, model]
command: claude --append-system-prompt "it's a `note`, {with} braces and {prompt-like} words --settings and --model in it" --session-id <sid> --model opus 'Read .claude/task-brief.md and start working as it says.'
agent: claude
runner: claude --append-system-prompt "it's a `note`, {with} braces and {prompt-like} words --settings and --model in it" --session-id {sessionId} --model {model} {prompt}
records: true
hooks: none
model: Some("opus")
note: None
[work --model]
ok
[worker resume]
command: claude --append-system-prompt "it's a `note`, {with} braces and {prompt-like} words --settings and --model in it" --resume sid-saved 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude --append-system-prompt "it's a `note`, {with} braces and {prompt-like} words --settings and --model in it" --resume {sessionId} --model {model} {prompt}
records: false
hooks: none
model: None
note: None
[worker resume, model]
command: claude --append-system-prompt "it's a `note`, {with} braces and {prompt-like} words --settings and --model in it" --resume sid-saved --model opus 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude --append-system-prompt "it's a `note`, {with} braces and {prompt-like} words --settings and --model in it" --resume {sessionId} --model {model} {prompt}
records: false
hooks: none
model: Some("opus")
note: None
[worker resume, saved model]
command: claude --append-system-prompt "it's a `note`, {with} braces and {prompt-like} words --settings and --model in it" --resume sid-saved --model sonnet 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude --append-system-prompt "it's a `note`, {with} braces and {prompt-like} words --settings and --model in it" --resume {sessionId} --model {model} {prompt}
records: false
hooks: none
model: Some("sonnet")
note: None
[resume]
ok
[resume --model]
ok
[hub start]
command: env ADJUTANT_HUB_SESSION=acme-widget/<sid> ADJUTANT_HUB_SERVE=acme-widget claude -n adjutant-acme-widget --session-id <sid> --permission-mode auto --settings <hooks> 'Fetch the core of the adj-hub procedure with adjutant_skill name=adj-hub (or `adj skill adj-hub` if that is not available), start the resident hub as it says, and fetch each section its index names when its trigger comes.'
agent: claude
runner: claude -n {name} --session-id {sessionId} --permission-mode auto {settings} {prompt}
records: true
resumed: false
auto: none
hooks: injected
[hub resume, nothing saved]
refused: adjutant-acme-widget has no saved session to resume. No hub of acme/widget has one.
A session is saved when a hub is started by a runner that takes {sessionId} (the built-in one does). Start a new one with `adj hub`.
[hub resume]
command: env ADJUTANT_HUB_SESSION=acme-widget/sid-hub ADJUTANT_HUB_SERVE=acme-widget claude -n adjutant-acme-widget --resume sid-hub --permission-mode auto --settings <hooks> 'The session has been resumed. First read the core again (adjutant_skill name=adj-hub, or `adj skill adj-hub`) since the conversation may have been compacted, then check the inbox with adjutant_pending, sort out anything waiting as on startup, and then go back to waiting.'
agent: claude
runner: claude -n {name} --resume {sessionId} --permission-mode auto {settings} {prompt}
records: true
resumed: true
auto: none
hooks: injected
[hub auto]
command: env ADJUTANT_HUB_SESSION=acme-widget/sid-hub ADJUTANT_HUB_SERVE=acme-widget claude -n adjutant-acme-widget --resume sid-hub --permission-mode auto --settings <hooks> 'The session has been resumed. First read the core again (adjutant_skill name=adj-hub, or `adj skill adj-hub`) since the conversation may have been compacted, then check the inbox with adjutant_pending, sort out anything waiting as on startup, and then go back to waiting.'
agent: claude
runner: claude -n {name} --resume {sessionId} --permission-mode auto {settings} {prompt}
records: true
resumed: true
auto: resuming
hooks: injected
[hub restart check]
ok
"##;
const WRAPPER_RESUME: &str = r##"settings: {"agentResumeRunner":"my-wrap --resume {sessionId}","hubAutoResumeHours":3.0,"hubServe":true,"hubWake":"(built-in)","julesKey":"(built-in)","notification":"true","readerIdleMinutes":60.0,"startupDashboard":true,"stuckAfterMinutes":120.0,"terminal":{"close":"(built-in)","preset":"iterm2","title":"(built-in)"},"workerWake":"(built-in)"}
[worker start]
command: claude --session-id <sid> --permission-mode auto --settings <hooks> 'Read .claude/task-brief.md and start working as it says.'
agent: claude
runner: claude --session-id {sessionId} --permission-mode auto {settings} {prompt}
records: true
hooks: injected
model: None
note: None
[worker start, model]
command: claude --model opus --session-id <sid> --permission-mode auto --settings <hooks> 'Read .claude/task-brief.md and start working as it says.'
agent: claude
runner: claude --session-id {sessionId} --permission-mode auto {settings} {prompt}
records: true
hooks: injected
model: Some("opus")
note: None
[work --model]
ok
[worker resume]
command: my-wrap --resume sid-saved 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: my-wrap
runner: my-wrap --resume {sessionId}
records: false
hooks: none
model: None
note: None
[worker resume, model]
refused: agentResumeRunner has no {model}, so a model cannot be passed to my-wrap
[worker resume, saved model]
command: my-wrap --resume sid-saved 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: my-wrap
runner: my-wrap --resume {sessionId}
records: false
hooks: none
model: Some("sonnet")
note: Some("the saved model sonnet is not passed: agentResumeRunner has no {model}, so a model cannot be passed to my-wrap")
[resume]
ok
[resume --model]
refused: agentResumeRunner has no {model}, so a model cannot be passed to my-wrap
[hub start]
command: env ADJUTANT_HUB_SESSION=acme-widget/<sid> ADJUTANT_HUB_SERVE=acme-widget claude -n adjutant-acme-widget --session-id <sid> --permission-mode auto --settings <hooks> 'Fetch the core of the adj-hub procedure with adjutant_skill name=adj-hub (or `adj skill adj-hub` if that is not available), start the resident hub as it says, and fetch each section its index names when its trigger comes.'
agent: claude
runner: claude -n {name} --session-id {sessionId} --permission-mode auto {settings} {prompt}
records: true
resumed: false
auto: none
hooks: injected
[hub resume, nothing saved]
refused: adjutant-acme-widget has no saved session to resume. No hub of acme/widget has one.
A session is saved when a hub is started by a runner that takes {sessionId} (the built-in one does). Start a new one with `adj hub`.
[hub resume]
command: env ADJUTANT_HUB_SESSION=acme-widget/sid-hub ADJUTANT_HUB_SERVE=acme-widget claude -n adjutant-acme-widget --resume sid-hub --permission-mode auto --settings <hooks> 'The session has been resumed. First read the core again (adjutant_skill name=adj-hub, or `adj skill adj-hub`) since the conversation may have been compacted, then check the inbox with adjutant_pending, sort out anything waiting as on startup, and then go back to waiting.'
agent: claude
runner: claude -n {name} --resume {sessionId} --permission-mode auto {settings} {prompt}
records: true
resumed: true
auto: none
hooks: injected
[hub auto]
command: env ADJUTANT_HUB_SESSION=acme-widget/sid-hub ADJUTANT_HUB_SERVE=acme-widget claude -n adjutant-acme-widget --resume sid-hub --permission-mode auto --settings <hooks> 'The session has been resumed. First read the core again (adjutant_skill name=adj-hub, or `adj skill adj-hub`) since the conversation may have been compacted, then check the inbox with adjutant_pending, sort out anything waiting as on startup, and then go back to waiting.'
agent: claude
runner: claude -n {name} --resume {sessionId} --permission-mode auto {settings} {prompt}
records: true
resumed: true
auto: resuming
hooks: injected
[hub restart check]
ok
"##;
const CODEX_NO_RESUME: &str = r##"settings: {"agentRunner":"codex {prompt}","hubAutoResumeHours":3.0,"hubRunner":"codex {prompt}","hubServe":true,"hubWake":"(built-in)","julesKey":"(built-in)","notification":"true","readerIdleMinutes":60.0,"startupDashboard":true,"stuckAfterMinutes":120.0,"terminal":{"close":"(built-in)","preset":"iterm2","title":"(built-in)"},"workerWake":"(built-in)"}
warning: hubRunner has no {name}: the hub still runs, but nothing a person reads will show which session it is
[worker start]
command: codex '[adjutant-launch <launch>]
Read .claude/task-brief.md and start working as it says.'
agent: codex
runner: codex {prompt}
records: false
hooks: none
model: None
note: None
[worker start, model]
refused: agentRunner has no {model}, so a model cannot be passed to codex
[work --model]
refused: agentRunner has no {model}, so a model cannot be passed to codex
[worker resume]
refused: agentResumeRunner cannot reopen this codex conversation
[worker resume, model]
refused: agentResumeRunner cannot reopen this codex conversation
[worker resume, saved model]
refused: agentResumeRunner cannot reopen this codex conversation
[resume]
refused: agentResumeRunner cannot reopen this codex conversation
[resume --model]
refused: agentResumeRunner cannot reopen this codex conversation
[hub start]
command: env ADJUTANT_HUB_SERVE=acme-widget codex '[adjutant-launch <launch>]
Fetch the core of the adj-hub procedure with adjutant_skill name=adj-hub (or `adj skill adj-hub` if that is not available), start the resident hub as it says, and fetch each section its index names when its trigger comes.'
agent: codex
runner: codex {prompt}
records: false
resumed: false
auto: none
hooks: none
[hub resume, nothing saved]
refused: adjutant-acme-widget has no saved session to resume. No hub of acme/widget has one.
A session is saved when a hub is started by a runner that takes {sessionId} (the built-in one does). Start a new one with `adj hub`.
[hub resume]
command: env ADJUTANT_HUB_SESSION=acme-widget/sid-hub ADJUTANT_HUB_SERVE=acme-widget claude -n adjutant-acme-widget --resume sid-hub --permission-mode auto --settings <hooks> 'The session has been resumed. First read the core again (adjutant_skill name=adj-hub, or `adj skill adj-hub`) since the conversation may have been compacted, then check the inbox with adjutant_pending, sort out anything waiting as on startup, and then go back to waiting.'
agent: claude
runner: claude -n {name} --resume {sessionId} --permission-mode auto {settings} {prompt}
records: true
resumed: true
auto: none
hooks: injected
[hub auto]
command: env ADJUTANT_HUB_SERVE=acme-widget codex '[adjutant-launch <launch>]
Fetch the core of the adj-hub procedure with adjutant_skill name=adj-hub (or `adj skill adj-hub` if that is not available), start the resident hub as it says, and fetch each section its index names when its trigger comes.'
agent: codex
runner: codex {prompt}
records: false
resumed: false
auto: skipped OwnRunner
hooks: none
[hub restart check]
refused: hubRunner is your own and hubResumeRunner is not set, so the built-in runner would reopen the session instead of yours
"##;
const MYTOOL: &str = r##"settings: {"agentRunner":"mytool run {prompt}","hubAutoResumeHours":3.0,"hubRunner":"mytool hub {name} {prompt}","hubServe":true,"hubWake":"(built-in)","julesKey":"(built-in)","notification":"true","readerIdleMinutes":60.0,"startupDashboard":true,"stuckAfterMinutes":120.0,"terminal":{"close":"(built-in)","preset":"iterm2","title":"(built-in)"},"workerWake":"(built-in)"}
[worker start]
command: mytool run 'Read .claude/task-brief.md and start working as it says.'
agent: mytool
runner: mytool run {prompt}
records: false
hooks: none
model: None
note: None
[worker start, model]
refused: agentRunner has no {model}, so a model cannot be passed to mytool
[work --model]
refused: agentRunner has no {model}, so a model cannot be passed to mytool
[worker resume]
command: claude --resume sid-saved --permission-mode auto --settings <hooks> 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude --resume {sessionId} --permission-mode auto {settings} {prompt}
records: false
hooks: injected
model: None
note: None
[worker resume, model]
command: claude --model opus --resume sid-saved --permission-mode auto --settings <hooks> 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude --resume {sessionId} --permission-mode auto {settings} {prompt}
records: false
hooks: injected
model: Some("opus")
note: None
[worker resume, saved model]
command: claude --model sonnet --resume sid-saved --permission-mode auto --settings <hooks> 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude --resume {sessionId} --permission-mode auto {settings} {prompt}
records: false
hooks: injected
model: Some("sonnet")
note: None
[resume]
ok
[resume --model]
ok
[hub start]
command: env ADJUTANT_HUB_SERVE=acme-widget mytool hub adjutant-acme-widget 'Fetch the core of the adj-hub procedure with adjutant_skill name=adj-hub (or `adj skill adj-hub` if that is not available), start the resident hub as it says, and fetch each section its index names when its trigger comes.'
agent: mytool
runner: mytool hub {name} {prompt}
records: false
resumed: false
auto: none
hooks: none
[hub resume, nothing saved]
refused: adjutant-acme-widget has no saved session to resume. No hub of acme/widget has one.
A session is saved when a hub is started by a runner that takes {sessionId} (the built-in one does). Start a new one with `adj hub`.
[hub resume]
command: env ADJUTANT_HUB_SESSION=acme-widget/sid-hub ADJUTANT_HUB_SERVE=acme-widget claude -n adjutant-acme-widget --resume sid-hub --permission-mode auto --settings <hooks> 'The session has been resumed. First read the core again (adjutant_skill name=adj-hub, or `adj skill adj-hub`) since the conversation may have been compacted, then check the inbox with adjutant_pending, sort out anything waiting as on startup, and then go back to waiting.'
agent: claude
runner: claude -n {name} --resume {sessionId} --permission-mode auto {settings} {prompt}
records: true
resumed: true
auto: none
hooks: injected
[hub auto]
command: env ADJUTANT_HUB_SERVE=acme-widget mytool hub adjutant-acme-widget 'Fetch the core of the adj-hub procedure with adjutant_skill name=adj-hub (or `adj skill adj-hub` if that is not available), start the resident hub as it says, and fetch each section its index names when its trigger comes.'
agent: mytool
runner: mytool hub {name} {prompt}
records: false
resumed: false
auto: skipped OwnRunner
hooks: none
[hub restart check]
refused: hubRunner is your own and hubResumeRunner is not set, so the built-in runner would reopen the session instead of yours
"##;
const LITERALS: &str = r##"settings: {"agentResumeRunner":"claude {args} --resume {sessionId} {prompt}","agentRunner":"claude {args} --session-id {sessionId} {prompt}","hubAutoResumeHours":3.0,"hubResumeRunner":"claude -n {name} {args} --model {model} --resume {sessionId} {prompt}","hubRunner":"claude -n {name} {args} --model {model} --session-id {sessionId} {prompt}","hubServe":true,"hubWake":"(built-in)","julesKey":"(built-in)","notification":"true","readerIdleMinutes":60.0,"startupDashboard":true,"stuckAfterMinutes":120.0,"terminal":{"close":"(built-in)","preset":"iterm2","title":"(built-in)"},"workerWake":"(built-in)"}
[worker start]
command: claude --settings <hooks> {args} --session-id <sid> 'Read .claude/task-brief.md and start working as it says.'
agent: claude
runner: claude {args} --session-id {sessionId} {prompt}
records: true
hooks: injected
model: None
note: None
[worker start, model]
command: claude --model opus --settings <hooks> {args} --session-id <sid> 'Read .claude/task-brief.md and start working as it says.'
agent: claude
runner: claude {args} --session-id {sessionId} {prompt}
records: true
hooks: injected
model: Some("opus")
note: None
[work --model]
ok
[worker resume]
command: claude --settings <hooks> {args} --resume sid-saved 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude {args} --resume {sessionId} {prompt}
records: false
hooks: injected
model: None
note: None
[worker resume, model]
command: claude --model opus --settings <hooks> {args} --resume sid-saved 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude {args} --resume {sessionId} {prompt}
records: false
hooks: injected
model: Some("opus")
note: None
[worker resume, saved model]
command: claude --model sonnet --settings <hooks> {args} --resume sid-saved 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude {args} --resume {sessionId} {prompt}
records: false
hooks: injected
model: Some("sonnet")
note: None
[resume]
ok
[resume --model]
ok
[hub start]
command: env ADJUTANT_HUB_SESSION=acme-widget/<sid> ADJUTANT_HUB_SERVE=acme-widget claude --settings <hooks> -n adjutant-acme-widget {args} --model {model} --session-id <sid> 'Fetch the core of the adj-hub procedure with adjutant_skill name=adj-hub (or `adj skill adj-hub` if that is not available), start the resident hub as it says, and fetch each section its index names when its trigger comes.'
agent: claude
runner: claude -n {name} {args} --model {model} --session-id {sessionId} {prompt}
records: true
resumed: false
auto: none
hooks: injected
[hub resume, nothing saved]
refused: adjutant-acme-widget has no saved session to resume. No hub of acme/widget has one.
A session is saved when a hub is started by a runner that takes {sessionId} (the built-in one does). Start a new one with `adj hub`.
[hub resume]
command: env ADJUTANT_HUB_SESSION=acme-widget/sid-hub ADJUTANT_HUB_SERVE=acme-widget claude --settings <hooks> -n adjutant-acme-widget {args} --model {model} --resume sid-hub 'The session has been resumed. First read the core again (adjutant_skill name=adj-hub, or `adj skill adj-hub`) since the conversation may have been compacted, then check the inbox with adjutant_pending, sort out anything waiting as on startup, and then go back to waiting.'
agent: claude
runner: claude -n {name} {args} --model {model} --resume {sessionId} {prompt}
records: true
resumed: true
auto: none
hooks: injected
[hub auto]
command: env ADJUTANT_HUB_SESSION=acme-widget/sid-hub ADJUTANT_HUB_SERVE=acme-widget claude --settings <hooks> -n adjutant-acme-widget {args} --model {model} --resume sid-hub 'The session has been resumed. First read the core again (adjutant_skill name=adj-hub, or `adj skill adj-hub`) since the conversation may have been compacted, then check the inbox with adjutant_pending, sort out anything waiting as on startup, and then go back to waiting.'
agent: claude
runner: claude -n {name} {args} --model {model} --resume {sessionId} {prompt}
records: true
resumed: true
auto: resuming
hooks: injected
[hub restart check]
ok
"##;
const REPOSITORY_OVER_DEFAULTS: &str = r##"settings: {"agentRunner":"claude --add-dir /tmp/repo {prompt}","hubAutoResumeHours":3.0,"hubResumeRunner":"claude -n {name} --resume {sessionId} {prompt}","hubRunner":"claude -n {name} --session-id {sessionId} {prompt}","hubServe":true,"hubWake":"(built-in)","julesKey":"(built-in)","notification":"true","readerIdleMinutes":60.0,"startupDashboard":true,"stuckAfterMinutes":120.0,"terminal":{"close":"(built-in)","preset":"iterm2","title":"(built-in)"},"workerWake":"(built-in)"}
warning: no task sources: treating this repository as unregistered
warning: ide is not set
[worker start]
command: claude --settings <hooks> --add-dir /tmp/repo 'Read .claude/task-brief.md and start working as it says.'
agent: claude
runner: claude --add-dir /tmp/repo {prompt}
records: false
hooks: injected
model: None
note: None
[worker start, model]
command: claude --model opus --settings <hooks> --add-dir /tmp/repo 'Read .claude/task-brief.md and start working as it says.'
agent: claude
runner: claude --add-dir /tmp/repo {prompt}
records: false
hooks: injected
model: Some("opus")
note: None
[work --model]
ok
[worker resume]
command: claude --resume sid-saved --permission-mode auto --settings <hooks> 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude --resume {sessionId} --permission-mode auto {settings} {prompt}
records: false
hooks: injected
model: None
note: None
[worker resume, model]
command: claude --model opus --resume sid-saved --permission-mode auto --settings <hooks> 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude --resume {sessionId} --permission-mode auto {settings} {prompt}
records: false
hooks: injected
model: Some("opus")
note: None
[worker resume, saved model]
command: claude --model sonnet --resume sid-saved --permission-mode auto --settings <hooks> 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude --resume {sessionId} --permission-mode auto {settings} {prompt}
records: false
hooks: injected
model: Some("sonnet")
note: None
[resume]
ok
[resume --model]
ok
[hub start]
command: env ADJUTANT_HUB_SESSION=acme-widget/<sid> ADJUTANT_HUB_SERVE=acme-widget claude --settings <hooks> -n adjutant-acme-widget --session-id <sid> 'Fetch the core of the adj-hub procedure with adjutant_skill name=adj-hub (or `adj skill adj-hub` if that is not available), start the resident hub as it says, and fetch each section its index names when its trigger comes.'
agent: claude
runner: claude -n {name} --session-id {sessionId} {prompt}
records: true
resumed: false
auto: none
hooks: injected
[hub resume, nothing saved]
refused: adjutant-acme-widget has no saved session to resume. No hub of acme/widget has one.
A session is saved when a hub is started by a runner that takes {sessionId} (the built-in one does). Start a new one with `adj hub`.
[hub resume]
command: env ADJUTANT_HUB_SESSION=acme-widget/sid-hub ADJUTANT_HUB_SERVE=acme-widget claude --settings <hooks> -n adjutant-acme-widget --resume sid-hub 'The session has been resumed. First read the core again (adjutant_skill name=adj-hub, or `adj skill adj-hub`) since the conversation may have been compacted, then check the inbox with adjutant_pending, sort out anything waiting as on startup, and then go back to waiting.'
agent: claude
runner: claude -n {name} --resume {sessionId} {prompt}
records: true
resumed: true
auto: none
hooks: injected
[hub auto]
command: env ADJUTANT_HUB_SESSION=acme-widget/sid-hub ADJUTANT_HUB_SERVE=acme-widget claude --settings <hooks> -n adjutant-acme-widget --resume sid-hub 'The session has been resumed. First read the core again (adjutant_skill name=adj-hub, or `adj skill adj-hub`) since the conversation may have been compacted, then check the inbox with adjutant_pending, sort out anything waiting as on startup, and then go back to waiting.'
agent: claude
runner: claude -n {name} --resume {sessionId} {prompt}
records: true
resumed: true
auto: resuming
hooks: injected
[hub restart check]
ok
"##;
const OWN_SETTINGS: &str = r##"settings: {"agentRunner":"claude --settings mine.json --session-id {sessionId} {prompt}","hubAutoResumeHours":3.0,"hubRunner":"claude -n {name} --settings mine.json --session-id {sessionId} {prompt}","hubServe":true,"hubWake":"(built-in)","julesKey":"(built-in)","notification":"true","readerIdleMinutes":60.0,"startupDashboard":true,"stuckAfterMinutes":120.0,"terminal":{"close":"(built-in)","preset":"iterm2","title":"(built-in)"},"workerWake":"(built-in)"}
[worker start]
command: claude --settings mine.json --session-id <sid> 'Read .claude/task-brief.md and start working as it says.'
agent: claude
runner: claude --settings mine.json --session-id {sessionId} {prompt}
records: true
hooks: none
model: None
note: None
[worker start, model]
command: claude --model opus --settings mine.json --session-id <sid> 'Read .claude/task-brief.md and start working as it says.'
agent: claude
runner: claude --settings mine.json --session-id {sessionId} {prompt}
records: true
hooks: none
model: Some("opus")
note: None
[work --model]
ok
[worker resume]
command: claude --resume sid-saved --permission-mode auto --settings <hooks> 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude --resume {sessionId} --permission-mode auto {settings} {prompt}
records: false
hooks: injected
model: None
note: None
[worker resume, model]
command: claude --model opus --resume sid-saved --permission-mode auto --settings <hooks> 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude --resume {sessionId} --permission-mode auto {settings} {prompt}
records: false
hooks: injected
model: Some("opus")
note: None
[worker resume, saved model]
command: claude --model sonnet --resume sid-saved --permission-mode auto --settings <hooks> 'The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.'
agent: claude
runner: claude --resume {sessionId} --permission-mode auto {settings} {prompt}
records: false
hooks: injected
model: Some("sonnet")
note: None
[resume]
ok
[resume --model]
ok
[hub start]
command: env ADJUTANT_HUB_SESSION=acme-widget/<sid> ADJUTANT_HUB_SERVE=acme-widget claude -n adjutant-acme-widget --settings mine.json --session-id <sid> 'Fetch the core of the adj-hub procedure with adjutant_skill name=adj-hub (or `adj skill adj-hub` if that is not available), start the resident hub as it says, and fetch each section its index names when its trigger comes.'
agent: claude
runner: claude -n {name} --settings mine.json --session-id {sessionId} {prompt}
records: true
resumed: false
auto: none
hooks: none
[hub resume, nothing saved]
refused: adjutant-acme-widget has no saved session to resume. No hub of acme/widget has one.
A session is saved when a hub is started by a runner that takes {sessionId} (the built-in one does). Start a new one with `adj hub`.
[hub resume]
command: env ADJUTANT_HUB_SESSION=acme-widget/sid-hub ADJUTANT_HUB_SERVE=acme-widget claude -n adjutant-acme-widget --resume sid-hub --permission-mode auto --settings <hooks> 'The session has been resumed. First read the core again (adjutant_skill name=adj-hub, or `adj skill adj-hub`) since the conversation may have been compacted, then check the inbox with adjutant_pending, sort out anything waiting as on startup, and then go back to waiting.'
agent: claude
runner: claude -n {name} --resume {sessionId} --permission-mode auto {settings} {prompt}
records: true
resumed: true
auto: none
hooks: injected
[hub auto]
command: env ADJUTANT_HUB_SESSION=acme-widget/<sid> ADJUTANT_HUB_SERVE=acme-widget claude -n adjutant-acme-widget --settings mine.json --session-id <sid> 'Fetch the core of the adj-hub procedure with adjutant_skill name=adj-hub (or `adj skill adj-hub` if that is not available), start the resident hub as it says, and fetch each section its index names when its trigger comes.'
agent: claude
runner: claude -n {name} --settings mine.json --session-id {sessionId} {prompt}
records: true
resumed: false
auto: skipped OwnRunner
hooks: none
[hub restart check]
refused: hubRunner is your own and hubResumeRunner is not set, so the built-in runner would reopen the session instead of yours
"##;
