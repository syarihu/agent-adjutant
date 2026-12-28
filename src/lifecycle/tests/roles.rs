//! Starting and reopening when `roles` or the board chooses the agent.

use crate::kernel::config::{RoleKey, config_path, role_choices_path};
use crate::kernel::identity::RepoInfo;
use crate::lifecycle::hub::{self, AutoResume, HubRequest, HubStart, Skip};
use crate::lifecycle::worker::{self, WorkerRequest};
use crate::registry::{self, StartedOn};
use crate::testing::Sandbox;
use std::path::Path;

fn request(wt: &Path, resume: bool) -> WorkerRequest {
    WorkerRequest {
        repo: Some("acme/widget".to_string()),
        hub: None,
        worktree: Some(wt.to_string_lossy().to_string()),
        title: Some("WID-1".to_string()),
        task: None,
        prompt: Some("go".to_string()),
        resume,
        model: None,
        agent: None,
        agent_from_record: false,
    }
}

fn worker_launch(wt: &Path, resume: bool) -> Result<Box<worker::Launch>, String> {
    match worker::plan_launch(&request(wt, resume))? {
        worker::Planned::Launch(launch) => Ok(launch),
        worker::Planned::Running { .. } => panic!("nothing is running"),
    }
}

fn hub_ctx(main: &Path) -> registry::Context {
    registry::context_of(RepoInfo {
        main: main.to_string_lossy().to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    })
    .unwrap()
}

fn hub_launch(ctx: &registry::Context, start: HubStart) -> Result<hub::Launch, String> {
    let request = HubRequest {
        start,
        dashboard: None,
        extra: Vec::new(),
    };
    match hub::plan_launch(ctx, &request)? {
        hub::Planned::Launch(launch) => Ok(launch),
        hub::Planned::Running(_) => panic!("no hub runs"),
    }
}

fn chosen(kept: &[(RoleKey, &str)]) -> registry::ChosenRoles {
    kept.iter()
        .map(|(role, name)| (*role, name.to_string()))
        .collect()
}

fn board_chooses(text: &str) {
    std::fs::write(role_choices_path(&config_path()), text).unwrap();
}

/// A hub session saved as started by `template` under the registry name `name`, alive just now.
fn saved_hub(ctx: &registry::Context, name: Option<&str>, template: &str) {
    registry::save_hub_session(
        &ctx.state,
        &ctx.repo.slug,
        &ctx.repo.nwo,
        None,
        &ctx.repo.hub_name,
        "sid-hub",
        Some(&StartedOn::from_runner(template).named(name)),
    )
    .unwrap();
    registry::touch_hub_session(&ctx.state, &ctx.repo.slug, "sid-hub").unwrap();
}

fn saved_worker(wt: &Path, name: Option<&str>, template: &str) {
    saved_worker_keeping(wt, name, template, &[]);
}

/// The same, started while `kept` was chosen.
fn saved_worker_keeping(wt: &Path, name: Option<&str>, template: &str, kept: &[(RoleKey, &str)]) {
    let mut started_on = StartedOn::from_runner(template).named(name);
    started_on.roles = chosen(kept);
    registry::save_worker_session(wt, "WID-1", None, None, "sid-1", None, Some(&started_on))
        .unwrap();
}

#[test]
fn a_fresh_worker_and_hub_are_started_on_the_chosen_agent() {
    let _sandbox = Sandbox::new(
        r#"{"repos": {}, "defaults": {"agentResumeRunner": "claude --resume {sessionId} {prompt}",
            "roles": {"worker": "codex", "hub": "agy"},
            "agents": {"codex": {"model": "o-mini"}}}}"#,
    );
    let dir = tempfile::tempdir().unwrap();
    let launch = worker_launch(dir.path(), false).unwrap();
    assert_eq!(
        launch.command,
        "codex --no-daemon --model o-mini --approve-for-me go"
    );
    assert_eq!(launch.started_on.agent_name.as_deref(), Some("codex"));
    let ctx = hub_ctx(dir.path());
    let launch = hub_launch(&ctx, HubStart::New).unwrap();
    assert!(launch.command.contains(" agy "), "{}", launch.command);
    assert_eq!(launch.started_on.agent_name.as_deref(), Some("agy"));

    board_chooses(r#"{"repos": {"acme/widget": {"worker": "claude"}}}"#);
    let launch = worker_launch(dir.path(), false).unwrap();
    assert!(launch.command.starts_with("claude "), "{}", launch.command);
}

#[test]
fn a_refused_start_leaves_no_slot_claim_record_or_tab() {
    for (roles, choices, hub_refused, worker_refused) in [
        (
            r#"{"worker": "nope", "hub": "nope"}"#,
            None,
            Some("nope"),
            Some("nope"),
        ),
        (r#"{"hub": "bare"}"#, None, Some("no hubRunner"), None),
        (
            r#"{"selfReview": "bare"}"#,
            None,
            None,
            Some("no selfReviewRunner"),
        ),
        (
            "{}",
            Some("not json"),
            Some("config.roles.json"),
            Some("config.roles.json"),
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let opened = dir.path().join("opened");
        let wt = dir.path().join("wt");
        std::fs::create_dir_all(&wt).unwrap();
        crate::testing::init_repo(&wt, "main");
        let sandbox = Sandbox::new(&format!(
            r#"{{"repos": {{}}, "terminal": {{"spawn": "touch {opened} # {{cwd}} {{command}}"}},
                "agents": {{"bare": {{"runner": "bare {{prompt}}"}}}}, "roles": {roles}}}"#,
            opened = opened.display()
        ));
        if let Some(choices) = choices {
            board_chooses(choices);
        }
        let ctx = hub_ctx(&wt);
        if let Some(reason) = worker_refused {
            let start = worker::StartRequest {
                hand_over: None,
                worktree: wt.to_string_lossy().to_string(),
                title: "T".to_string(),
                task: None,
                prompt: None,
                repo: None,
                model: None,
                agent: None,
                agent_from_record: false,
            };
            let why = worker::start(&ctx, &start, false).err().unwrap();
            assert!(why.contains(reason), "{why}");
            let why = worker_launch(&wt, false).err().unwrap();
            assert!(why.contains(reason), "{why}");
            assert!(!wt.join(".claude").exists(), "{roles}");
        }
        if let Some(reason) = hub_refused {
            for start in [HubStart::New, HubStart::Auto] {
                let why =
                    hub::hub_in_tab(&ctx, None, &[], start, None, &ctx.settings.terminal, false)
                        .err()
                        .unwrap();
                assert!(why.contains(reason), "{why}");
                let why = hub_launch(&ctx, start).unwrap_err();
                assert!(why.contains(reason), "{why}");
            }
            assert!(
                !sandbox
                    .state()
                    .join("hubs")
                    .join("acme-widget.json")
                    .exists(),
                "{roles}"
            );
        }
        assert!(!opened.exists(), "{roles}");
    }
}

#[test]
fn a_worker_session_is_reopened_on_its_own_agent_whatever_is_chosen_now() {
    let _sandbox = Sandbox::new(
        r#"{"repos": {}, "defaults": {
            "agentResumeRunner": "claude --mine --resume {sessionId} {prompt}",
            "roles": {"worker": "codex"}}}"#,
    );
    let dir = tempfile::tempdir().unwrap();
    let wt = dir.path();

    // Named claude and chosen at its start: the entry that started it, not the older key.
    saved_worker_keeping(
        wt,
        Some("claude"),
        "claude {prompt}",
        &[(RoleKey::Worker, "claude")],
    );
    let launch = worker_launch(wt, true).unwrap();
    assert!(!launch.command.contains("--mine"), "{}", launch.command);
    assert!(
        launch.command.contains("--resume sid-1"),
        "{}",
        launch.command
    );

    // Named claude with nothing chosen at its start: its own resume command still reopens it,
    // whatever is chosen now.
    saved_worker(wt, Some("claude"), "claude {prompt}");
    let launch = worker_launch(wt, true).unwrap();
    assert!(launch.command.contains("--mine"), "{}", launch.command);
    assert_eq!(launch.started_on.roles, chosen(&[]));

    saved_worker(wt, Some("codex"), "codex {prompt}");
    board_chooses(r#"{"repos": {"acme/widget": {"worker": "claude"}}}"#);
    let launch = worker_launch(wt, true).unwrap();
    assert!(
        launch.command.starts_with("codex resume sid-1"),
        "{}",
        launch.command
    );

    // Started from the older key: reopened by it, as before.
    saved_worker(wt, None, "claude {prompt}");
    let launch = worker_launch(wt, true).unwrap();
    assert!(launch.command.contains("--mine"), "{}", launch.command);

    // A choice that could not be started does not stand in the way of a resume.
    board_chooses("not json");
    assert!(worker_launch(wt, true).is_ok());
}

#[test]
fn what_is_chosen_is_kept_from_a_fresh_start_through_a_resume() {
    let _sandbox = Sandbox::new(
        r#"{"repos": {}, "roles": {"worker": "claude", "selfReview": "codex", "hub": "claude"}}"#,
    );
    let dir = tempfile::tempdir().unwrap();
    let wt = dir.path();
    let at_start = chosen(&[(RoleKey::Worker, "claude"), (RoleKey::SelfReview, "codex")]);
    let launch = worker_launch(wt, false).unwrap();
    assert_eq!(launch.started_on.roles, at_start);
    registry::save_worker_session(
        wt,
        "WID-1",
        None,
        None,
        "sid-1",
        None,
        Some(&launch.started_on),
    )
    .unwrap();

    board_chooses(r#"{"repos": {"acme/widget": {"selfReview": "auto", "hub": "agy"}}}"#);
    let again = worker_launch(wt, true).unwrap();
    assert_eq!(again.started_on.roles, at_start);

    let ctx = hub_ctx(wt);
    let hub = hub_launch(&ctx, HubStart::New).unwrap();
    assert_eq!(hub.started_on.roles, chosen(&[(RoleKey::Hub, "agy")]));
    saved_hub(&ctx, Some("claude"), "claude {prompt}");
    let resumed = hub_launch(&ctx, HubStart::Resume).unwrap();
    assert_eq!(resumed.started_on.roles, chosen(&[]));
}

#[test]
fn a_start_with_nothing_chosen_records_no_roles() {
    let _sandbox = Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let launch = worker_launch(dir.path(), false).unwrap();
    assert!(launch.started_on.roles.is_empty());
    registry::register_worker(dir.path(), "t", None, None, None, Some(&launch.started_on)).unwrap();
    let registry::Recorded::Found(record) = registry::read_worker_record(dir.path()) else {
        panic!("a record was written");
    };
    assert!(!record.other.contains_key("roles"));
}

#[test]
fn a_named_claude_session_keeps_ones_own_resume_runner_while_nothing_is_chosen() {
    let _sandbox = Sandbox::new(
        r#"{"repos": {}, "defaults": {
            "agentResumeRunner": "claude --mine --resume {sessionId} {prompt}"}}"#,
    );
    let dir = tempfile::tempdir().unwrap();
    saved_worker(dir.path(), Some("claude"), "claude {prompt}");
    let launch = worker_launch(dir.path(), true).unwrap();
    assert!(launch.command.contains("--mine"), "{}", launch.command);
}

#[test]
fn a_plain_start_does_not_come_back_to_another_agent_than_the_chosen_one() {
    let _sandbox = Sandbox::new(r#"{"repos": {}, "roles": {"hub": "codex"}}"#);
    let dir = tempfile::tempdir().unwrap();
    let ctx = hub_ctx(dir.path());
    for (name, template, last) in [
        (Some("claude"), "claude {prompt}", "claude"),
        (None, "claude {prompt}", "claude"),
        (None, "agy -i {prompt}", "agy"),
    ] {
        saved_hub(&ctx, name, template);
        let launch = hub_launch(&ctx, HubStart::Auto).unwrap();
        assert!(launch.resumed.is_none());
        assert_eq!(
            launch.auto,
            Some(AutoResume::Skipped(Skip::OtherAgent {
                last: last.to_string(),
                chosen: "codex".to_string(),
                session: "sid-hub".to_string(),
            }))
        );
    }
    // Asked for outright, it is reopened on the agent it was on.
    saved_hub(&ctx, Some("claude"), "claude {prompt}");
    let launch = hub_launch(&ctx, HubStart::Resume).unwrap();
    assert!(launch.command.contains(" claude "), "{}", launch.command);
}

#[test]
fn a_plain_start_comes_back_to_a_session_of_the_chosen_agent() {
    let _sandbox = Sandbox::new(r#"{"repos": {}, "roles": {"hub": "claude"}}"#);
    let dir = tempfile::tempdir().unwrap();
    let ctx = hub_ctx(dir.path());
    for name in [Some("claude"), None] {
        saved_hub(&ctx, name, "claude {prompt}");
        let launch = hub_launch(&ctx, HubStart::Auto).unwrap();
        assert!(launch.resumed.is_some(), "{name:?}");
    }
}

#[test]
fn a_hub_session_is_come_back_to_as_before_while_nothing_is_chosen() {
    let _sandbox = Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let ctx = hub_ctx(dir.path());
    // A session of another program is not told apart while nothing is chosen.
    saved_hub(&ctx, None, "agy -i {prompt}");
    let launch = hub_launch(&ctx, HubStart::Auto).unwrap();
    assert!(launch.resumed.is_some());
    assert_eq!(ctx.settings.roles.get(RoleKey::Hub), None);
}

#[test]
fn a_hubs_own_resume_runner_reopens_a_session_started_with_nothing_chosen() {
    let _sandbox = Sandbox::new(
        r#"{"repos": {}, "roles": {"hub": "claude"}, "defaults": {
            "hubResumeRunner": "claude --mine -n {name} --resume {sessionId} {prompt}"}}"#,
    );
    let dir = tempfile::tempdir().unwrap();
    let ctx = hub_ctx(dir.path());
    saved_hub(&ctx, Some("claude"), "claude {prompt}");
    let launch = hub_launch(&ctx, HubStart::Resume).unwrap();
    assert!(launch.command.contains("--mine"), "{}", launch.command);

    let mut started_on = StartedOn::from_runner("claude {prompt}").named(Some("claude"));
    started_on.roles = chosen(&[(RoleKey::Hub, "claude")]);
    registry::save_hub_session(
        &ctx.state,
        &ctx.repo.slug,
        &ctx.repo.nwo,
        None,
        &ctx.repo.hub_name,
        "sid-hub",
        Some(&started_on),
    )
    .unwrap();
    let launch = hub_launch(&ctx, HubStart::Resume).unwrap();
    assert!(!launch.command.contains("--mine"), "{}", launch.command);
}

#[test]
fn a_session_saved_for_a_joined_worker_keeps_what_was_chosen_for_it() {
    let _sandbox = Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let wt = dir.path();
    let mut started_on = StartedOn::from_runner("codex {prompt}");
    started_on.roles = chosen(&[(RoleKey::SelfReview, "codex")]);
    registry::register_worker(wt, "t", None, None, None, Some(&started_on)).unwrap();
    let registry::Recorded::Found(record) = registry::read_worker_record(wt) else {
        panic!("a record was written");
    };
    registry::prepare_joined_worker_session(
        wt,
        record.pid.map(|pid| u32::try_from(pid).unwrap()),
        record.started_at.as_deref(),
        "sid-joined",
        "codex",
        false,
    )
    .unwrap()
    .unwrap()
    .publish()
    .unwrap();
    assert_eq!(
        registry::worker_session(wt).unwrap().kept_roles(),
        started_on.roles
    );
}
