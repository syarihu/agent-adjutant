use super::*;
use crate::testing::Sandbox;

#[test]
fn the_ledger_comes_before_the_record_and_the_record_before_the_saved_session() {
    let of = session_program;
    assert_eq!(of(Some("agy"), Some("claude"), Some("codex")), Some("agy"));
    assert_eq!(of(Some(" "), Some("claude"), Some("codex")), Some("claude"));
    assert_eq!(of(None, Some(""), Some(" codex ")), Some("codex"));
    assert_eq!(of(None, None, None), None);
}

#[test]
fn a_procedure_takes_the_running_workers_program_and_the_hubs_for_a_hub() {
    let sandbox = Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    crate::testing::init_repo(dir.path(), "main");
    let cwd = Some(dir.path());
    assert_eq!(procedure_program(cwd, "adj-worker"), None);

    let info = crate::kernel::identity::resolve_in(cwd, None, None).unwrap();
    claim_hub(
        &sandbox.state(),
        &info.slug,
        &info.hub_name,
        &info.main,
        true,
        None,
        None,
        Some(&StartedOn::from_runner("agy -i {prompt}")),
    )
    .unwrap();
    // With no worker in the worktree, the hub's.
    assert_eq!(procedure_program(cwd, "adj-report").as_deref(), Some("agy"));

    let started_on = StartedOn::from_runner("codex {prompt}");
    register_worker(dir.path(), "t", None, None, None, Some(&started_on)).unwrap();
    assert_eq!(
        procedure_program(cwd, "adj-worker").as_deref(),
        Some("codex")
    );
    assert_eq!(procedure_program(cwd, "adj-hub").as_deref(), Some("agy"));
    assert_eq!(procedure_program(cwd, "adj-reviewer"), None);

    // A worker that has ended says nothing about who reads now.
    unregister_worker(dir.path()).unwrap();
    assert_eq!(procedure_program(cwd, "adj-worker").as_deref(), Some("agy"));
}

#[test]
fn a_procedure_reads_the_hub_it_is_addressed_to_and_not_the_repositorys_own() {
    let sandbox = Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    crate::testing::init_repo(dir.path(), "main");
    let cwd = Some(dir.path());
    for (key, template) in [(None, "agy -i {prompt}"), (Some("WID-1"), "codex {prompt}")] {
        let info = crate::kernel::identity::resolve_in(cwd, None, key).unwrap();
        claim_hub(
            &sandbox.state(),
            &info.slug,
            &info.hub_name,
            &info.main,
            true,
            key,
            None,
            Some(&StartedOn::from_runner(template)),
        )
        .unwrap();
    }
    assert_eq!(procedure_program(cwd, "adj-hub").as_deref(), Some("agy"));
    let _hub = crate::testing::EnvVar::set(&sandbox, crate::infra::env::HUB_ENV, "WID-1");
    assert_eq!(procedure_program(cwd, "adj-hub").as_deref(), Some("codex"));
}

#[test]
fn what_is_chosen_now_is_not_the_dialect_of_a_running_session_that_says_no_program() {
    let _sandbox = Sandbox::new(r#"{"repos": {}, "roles": {"worker": "agy"}}"#);
    let dir = tempfile::tempdir().unwrap();
    crate::testing::init_repo(dir.path(), "main");
    let cwd = Some(dir.path());
    // With no session, the config and its choice say what would be started.
    assert_eq!(procedure_program(cwd, "adj-worker"), None);
    register_worker(dir.path(), "t", None, None, None, None).unwrap();
    assert_eq!(
        procedure_program(cwd, "adj-worker").as_deref(),
        Some("claude")
    );
}

#[test]
fn a_session_whose_running_cannot_be_told_keeps_its_own_program() {
    let dir = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".claude")).unwrap();
    std::fs::write(
        dir.path().join(".claude/adjutant-worker.json"),
        r#"{"pid": 7, "psStarted": "then", "agent": "codex"}"#,
    )
    .unwrap();
    // The processes cannot be listed.
    let table = ProcessTable::fixed(None);
    assert_eq!(
        worker_program(state.path(), &table, dir.path()).as_deref(),
        Some("codex")
    );
    let gone = ProcessTable::fixed(Some(Default::default()));
    assert_eq!(worker_program(state.path(), &gone, dir.path()), None);
}

#[test]
fn only_a_resume_command_set_still_answers_with_the_built_in_start() {
    let sandbox = Sandbox::new(
        r#"{"repos": {}, "roles": {"worker": "agy", "hub": "agy"},
            "agentResumeRunner": "mine {sessionId}", "hubResumeRunner": "mine {sessionId}"}"#,
    );
    let dir = tempfile::tempdir().unwrap();
    crate::testing::init_repo(dir.path(), "main");
    let cwd = Some(dir.path());
    let info = crate::kernel::identity::resolve_in(cwd, None, None).unwrap();
    claim_hub(
        &sandbox.state(),
        &info.slug,
        &info.hub_name,
        &info.main,
        true,
        None,
        None,
        None,
    )
    .unwrap();
    assert_eq!(procedure_program(cwd, "adj-hub").as_deref(), Some("claude"));
    register_worker(dir.path(), "t", None, None, None, None).unwrap();
    assert_eq!(
        procedure_program(cwd, "adj-worker").as_deref(),
        Some("claude")
    );
}
