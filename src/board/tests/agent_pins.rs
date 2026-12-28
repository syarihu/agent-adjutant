//! The board's refusals for each shape of agent configuration, written out in full so a change
//! to how agents are chosen cannot reword or move one for an existing setup.

use super::session;
use crate::board::session::{StartSession, start};
use crate::board::{Server, hub_resume_refusal, resume_refusal, worker_resume_refusal};
use crate::kernel::config;
use std::fmt::Write as _;
use std::sync::Arc;

/// What the board says under `keys`, set in `defaults`, with tmux as the terminal.
fn refusals(keys: &str) -> String {
    let _sandbox = crate::testing::Sandbox::new(&format!(
        r#"{{"repos": {{}}, "terminal": {{"preset": "tmux"}}, "defaults": {{{keys}}}}}"#
    ));
    let settings = config::resolve_config("acme/widget").unwrap().settings;
    let mut out = String::new();
    writeln!(out, "resume: {:?}", resume_refusal(&settings)).unwrap();
    writeln!(out, "hub resume: {:?}", hub_resume_refusal(&settings)).unwrap();
    for (agent, matches) in [
        ("claude", None),
        ("codex", Some(false)),
        ("codex", Some(true)),
    ] {
        let mut row = session("worker-a", "tmux", None, false);
        row.agent = agent.to_string();
        row.resume_runner_matches = matches;
        let refusal = worker_resume_refusal(&settings, &row);
        writeln!(out, "worker {agent} {matches:?}: {refusal:?}").unwrap();
    }

    let dir = tempfile::tempdir().unwrap();
    let repo = crate::kernel::identity::RepoInfo {
        main: dir.path().to_string_lossy().to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    };
    let server = Server {
        ctx: crate::registry::context_of(repo).unwrap(),
        token: String::new(),
        port: 0,
        resident: false,
        jules: Arc::default(),
        hub_titles: Arc::default(),
        last_lines: Arc::default(),
        prompts: Arc::default(),
        diffs: Arc::default(),
        record_cache: Arc::default(),
        machine: Default::default(),
        terminals: Arc::default(),
        pr_poll: None,
        waits: Arc::default(),
    };
    let asked = StartSession {
        instruction: String::new(),
        agent: Some("nope".to_string()),
        chosen_agent: None,
        worktree_name: None,
        hub: None,
    };
    let refused = start(&server, asked).err();
    writeln!(out, "start a session: {refused:?}").unwrap();
    out
}

#[test]
fn the_board_refuses_as_before() {
    let mut out = String::new();
    for (name, keys) in [
        ("nothing", ""),
        ("agent runner", r#""agentRunner": "claude {prompt}""#),
        ("codex", r#""agentRunner": "codex {prompt}""#),
        (
            "mytool",
            r#""agentRunner": "mytool {prompt}", "hubRunner": "mytool {name} {prompt}""#,
        ),
        (
            "wrapper resume",
            r#""agentResumeRunner": "my-wrap --resume {sessionId}""#,
        ),
        (
            "resume without an id",
            r#""agentResumeRunner": "my-wrap {prompt}", "hubResumeRunner": "my-wrap {prompt}""#,
        ),
        (
            "both",
            r#""agentRunner": "codex {prompt}", "agentResumeRunner": "codex resume {sessionId} {prompt}",
               "hubRunner": "codex {prompt}", "hubResumeRunner": "codex resume {sessionId} {prompt}""#,
        ),
    ] {
        writeln!(out, "== {name}\n{}", refusals(keys)).unwrap();
    }
    assert_eq!(out, REFUSALS, "\n----- actual -----\n{out}");
}

const REFUSALS: &str = r##"== nothing
resume: None
hub resume: None
worker claude None: None
worker codex Some(false): Some("agentResumeRunner cannot reopen this codex conversation")
worker codex Some(true): None
start a session: Some("only claude can be started: it is the agent the worker runner is set to")

== agent runner
resume: None
hub resume: None
worker claude None: None
worker codex Some(false): Some("agentResumeRunner cannot reopen this codex conversation")
worker codex Some(true): None
start a session: Some("only claude can be started: it is the agent the worker runner is set to")

== codex
resume: Some("codex has no agentResumeRunner, so it cannot be resumed")
hub resume: None
worker claude None: Some("codex has no agentResumeRunner, so it cannot be resumed")
worker codex Some(false): Some("agentResumeRunner cannot reopen this codex conversation")
worker codex Some(true): None
start a session: Some("only codex can be started: it is the agent the worker runner is set to")

== mytool
resume: Some("mytool has no agentResumeRunner, so it cannot be resumed")
hub resume: Some("hubRunner is your own and hubResumeRunner is not set, so the built-in runner would reopen the session instead of yours")
worker claude None: Some("mytool has no agentResumeRunner, so it cannot be resumed")
worker codex Some(false): Some("agentResumeRunner cannot reopen this codex conversation")
worker codex Some(true): None
start a session: Some("only mytool can be started: it is the agent the worker runner is set to")

== wrapper resume
resume: None
hub resume: None
worker claude None: None
worker codex Some(false): Some("agentResumeRunner cannot reopen this codex conversation")
worker codex Some(true): None
start a session: Some("only claude can be started: it is the agent the worker runner is set to")

== resume without an id
resume: Some("agentResumeRunner has no {sessionId}, so it cannot be told which session to reopen")
hub resume: Some("hubResumeRunner has no {sessionId}, so it cannot be told which session to reopen")
worker claude None: Some("agentResumeRunner has no {sessionId}, so it cannot be told which session to reopen")
worker codex Some(false): Some("agentResumeRunner cannot reopen this codex conversation")
worker codex Some(true): None
start a session: Some("only claude can be started: it is the agent the worker runner is set to")

== both
resume: None
hub resume: None
worker claude None: None
worker codex Some(false): Some("agentResumeRunner cannot reopen this codex conversation")
worker codex Some(true): None
start a session: Some("only codex can be started: it is the agent the worker runner is set to")

"##;
