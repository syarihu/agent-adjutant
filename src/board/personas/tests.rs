use super::*;
use crate::registry::{
    ensure_personas, ensure_worker_persona_key, persona_hub_owner, persona_task_owner,
    read_personas, save_worker_session, set_personas_enabled,
};
use crate::task;
use serde_json::json;

/// A state root with one repository's board whose checkout is a real git repository.
struct World {
    root: tempfile::TempDir,
    main: tempfile::TempDir,
    _sandbox: crate::testing::Sandbox,
}

impl World {
    fn new() -> World {
        let sandbox = crate::testing::Sandbox::empty();
        let root = tempfile::tempdir().unwrap();
        let main = tempfile::tempdir().unwrap();
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .current_dir(main.path())
                .status()
                .unwrap()
                .success()
        );
        let slug = crate::kernel::identity::slug_for("acme/widget", None);
        std::fs::create_dir_all(root.path().join("boards")).unwrap();
        std::fs::write(
            root.path().join("boards").join(format!("{slug}.json")),
            json!({"main": main.path(), "nwo": "acme/widget", "hub": null}).to_string(),
        )
        .unwrap();
        World {
            root,
            main,
            _sandbox: sandbox,
        }
    }

    fn slug(&self) -> String {
        crate::kernel::identity::slug_for("acme/widget", None)
    }

    fn task(&self, id: &str, status: task::Status) {
        let mut t = task::Task::new(
            id.to_string(),
            task::Kind::Start,
            id.to_string(),
            task::DoneWhen::Pr,
            "20261001T000000Z",
        );
        t.status = status;
        let dir = self.root.path().join("tasks").join(self.slug());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(format!("{id}.json")),
            serde_json::to_string(&t).unwrap(),
        )
        .unwrap();
    }
}

/// What a case does to a world to make one thing in it unreadable.
type Spoil = fn(&World);

fn sorted(set: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut all: Vec<String> = set.into_iter().collect();
    all.sort();
    all
}

#[test]
fn what_is_kept_and_who_is_named_are_different_sets() {
    let w = World::new();
    w.task("open", task::Status::Dispatched);
    w.task("waiting", task::Status::Backlog);
    w.task("done", task::Status::Done);
    w.task("gone", task::Status::Cancelled);
    // The main checkout has a worker on `open`, and a saved session of its own would carry a key.
    save_worker_session(w.main.path(), "t", None, Some("open"), "sid", None, None).unwrap();
    let live = live_personas(w.root.path()).unwrap();
    let slug = w.slug();
    assert_eq!(
        sorted(live.retain.iter().cloned()),
        sorted([
            persona_task_owner(&slug, "open"),
            persona_task_owner(&slug, "waiting"),
            persona_hub_owner(&slug),
        ])
    );
    // A backlog task has no session: it keeps a name it has but is not given one.
    assert_eq!(
        live.targets,
        sorted([persona_task_owner(&slug, "open"), persona_hub_owner(&slug)])
    );
}

#[test]
fn a_taskless_worker_with_a_key_is_kept_and_named_and_one_whose_task_is_done_is_not_a_target() {
    let w = World::new();
    w.task("done", task::Status::Done);
    save_worker_session(w.main.path(), "t", None, None, "sid", None, None).unwrap();
    let key = ensure_worker_persona_key(w.main.path()).unwrap().unwrap();
    let live = live_personas(w.root.path()).unwrap();
    assert!(live.retain.contains(&key) && live.targets.contains(&key));

    save_worker_session(w.main.path(), "t", None, Some("done"), "sid", None, None).unwrap();
    let live = live_personas(w.root.path()).unwrap();
    assert!(
        !live
            .targets
            .contains(&persona_task_owner(&w.slug(), "done"))
    );
}

#[test]
fn a_backlog_does_not_use_up_the_pool() {
    let w = World::new();
    for n in 0..60 {
        w.task(&format!("t{n}"), task::Status::Backlog);
    }
    switch_personas(w.root.path(), true).unwrap();
    let read = read_personas(w.root.path(), None);
    assert!(read.of(&persona_hub_owner(&w.slug())).is_some());
    assert!((0..60).all(|n| {
        read.of(&persona_task_owner(&w.slug(), &format!("t{n}")))
            .is_none()
    }));
}

#[test]
fn the_code_review_hub_is_kept_and_named_while_its_record_exists() {
    let w = World::new();
    let hub = persona_hub_owner(crate::kernel::identity::REVIEW_SLUG);
    assert!(!live_personas(w.root.path()).unwrap().retain.contains(&hub));
    std::fs::create_dir_all(w.root.path().join("hubs")).unwrap();
    std::fs::write(
        w.root.path().join("hubs").join("review.json"),
        json!({"hubName": "adjutant-review", "cwd": "/x", "pid": 1}).to_string(),
    )
    .unwrap();
    let live = live_personas(w.root.path()).unwrap();
    assert!(live.retain.contains(&hub) && live.targets.contains(&hub));
}

#[test]
fn a_sweep_frees_the_names_of_what_is_gone_and_keeps_the_rest() {
    let w = World::new();
    w.task("open", task::Status::Dispatched);
    w.task("done", task::Status::Done);
    set_personas_enabled(w.root.path(), true).unwrap();
    let slug = w.slug();
    let owners = vec![
        persona_task_owner(&slug, "open"),
        persona_task_owner(&slug, "done"),
        persona_task_owner(&slug, "removed"),
    ];
    ensure_personas(w.root.path(), None, &owners).unwrap();
    assert_eq!(sweep_personas(w.root.path()).unwrap(), 2);
    let read = read_personas(w.root.path(), None);
    assert!(read.of(&owners[0]).is_some());
    assert!(read.of(&owners[1]).is_none() && read.of(&owners[2]).is_none());
}

/// Each of these leaves the live set unknown, so the sweep frees nobody.
#[test]
fn a_sweep_that_cannot_read_what_it_needs_frees_nothing() {
    let cases: [(&str, Spoil); 5] = [
        ("a task record", |w| {
            std::fs::write(
                w.root
                    .path()
                    .join("tasks")
                    .join(w.slug())
                    .join("broken.json"),
                "{not json",
            )
            .unwrap()
        }),
        ("an address entry that is not JSON", |w| {
            std::fs::write(w.root.path().join("boards").join("broken.json"), "{oops").unwrap()
        }),
        ("an address entry with nothing in it", |w| {
            std::fs::write(w.root.path().join("boards").join("empty.json"), "{}").unwrap()
        }),
        ("a damaged saved session", |w| {
            std::fs::create_dir_all(w.main.path().join(".claude")).unwrap();
            std::fs::write(
                w.main.path().join(".claude").join("adjutant-session.json"),
                "{oops",
            )
            .unwrap()
        }),
        ("a damaged worker record", |w| {
            std::fs::create_dir_all(w.main.path().join(".claude")).unwrap();
            std::fs::write(
                w.main.path().join(".claude").join("adjutant-worker.json"),
                "[]",
            )
            .unwrap()
        }),
    ];
    for (what, spoil) in cases {
        let w = World::new();
        w.task("open", task::Status::Dispatched);
        set_personas_enabled(w.root.path(), true).unwrap();
        let owner = persona_task_owner(&w.slug(), "open");
        ensure_personas(w.root.path(), None, std::slice::from_ref(&owner)).unwrap();
        spoil(&w);
        assert!(sweep_personas(w.root.path()).is_err(), "{what}");
        assert!(
            read_personas(w.root.path(), None).of(&owner).is_some(),
            "{what}"
        );
    }
}

#[test]
fn an_address_entry_whose_checkout_is_gone_is_only_left_out() {
    let w = World::new();
    std::fs::write(
        w.root.path().join("boards").join("stale.json"),
        json!({"main": "/nonexistent/checkout", "nwo": "acme/gone", "hub": null}).to_string(),
    )
    .unwrap();
    let live = live_personas(w.root.path()).unwrap();
    assert!(live.retain.contains(&persona_hub_owner(&w.slug())));
}

#[test]
fn switching_on_names_every_session_and_off_then_on_gives_the_same_names() {
    let w = World::new();
    w.task("open", task::Status::Dispatched);
    save_worker_session(w.main.path(), "t", None, Some("open"), "sid", None, None).unwrap();
    let slug = w.slug();
    switch_personas(w.root.path(), true).unwrap();
    let first = read_personas(w.root.path(), None);
    let task_name = first
        .of(&persona_task_owner(&slug, "open"))
        .cloned()
        .unwrap();
    let hub_name = first.of(&persona_hub_owner(&slug)).cloned().unwrap();
    switch_personas(w.root.path(), false).unwrap();
    assert!(
        read_personas(w.root.path(), None)
            .of(&persona_hub_owner(&slug))
            .is_none()
    );
    switch_personas(w.root.path(), true).unwrap();
    let again = read_personas(w.root.path(), None);
    assert_eq!(
        again.of(&persona_task_owner(&slug, "open")),
        Some(&task_name)
    );
    assert_eq!(again.of(&persona_hub_owner(&slug)), Some(&hub_name));
}

/// The assignments in the book, as written.
fn held(root: &std::path::Path) -> serde_json::Map<String, serde_json::Value> {
    let text = std::fs::read_to_string(root.join("personas.json")).unwrap();
    let book: serde_json::Value = serde_json::from_str(&text).unwrap();
    book["assignments"].as_object().cloned().unwrap_or_default()
}

/// Restores the working directory a launch changes, so the next test is not left standing in a tempdir.
struct RestoreCwd(std::path::PathBuf);

impl Drop for RestoreCwd {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.0);
    }
}

#[test]
fn a_worker_launched_where_no_board_is_known_is_not_named_so_the_sweep_has_nothing_to_take() {
    use crate::lifecycle::worker::{Planned, WorkerRequest, plan_launch, register_launch};
    let _sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let _cwd = RestoreCwd(std::env::current_dir().unwrap());
    save_worker_session(dir.path(), "WID-1", None, None, "sid-1", None, None).unwrap();
    let Ok(Planned::Launch(launch)) = plan_launch(&WorkerRequest {
        repo: Some("acme/widget".to_string()),
        hub: None,
        worktree: Some(dir.path().to_string_lossy().to_string()),
        title: Some("WID-1".to_string()),
        task: None,
        prompt: None,
        resume: true,
        model: None,
    }) else {
        panic!("expected planned launch");
    };
    set_personas_enabled(&launch.ctx.state, true).unwrap();
    register_launch(&launch).unwrap();
    let read = read_personas(&launch.ctx.state, None);
    assert!(
        crate::registry::persona_owner_of_worker("acme/widget", dir.path())
            .is_none_or(|owner| read.of(&owner).is_none())
    );
    assert_eq!(sweep_personas(&launch.ctx.state).unwrap(), 0);
    assert!(held(&launch.ctx.state).is_empty());
}

/// A link writes the task into the saved session first and moves the name second; a sweep that runs
/// between the two must not take the name that is about to move.
#[test]
fn a_sweep_between_a_links_session_rewrite_and_its_rekey_keeps_the_name() {
    let w = World::new();
    w.task("t1", task::Status::Dispatched);
    set_personas_enabled(w.root.path(), true).unwrap();
    save_worker_session(w.main.path(), "t", None, None, "sid", None, None).unwrap();
    let key = ensure_worker_persona_key(w.main.path()).unwrap().unwrap();
    ensure_personas(w.root.path(), None, std::slice::from_ref(&key)).unwrap();
    // The session now names the task and still carries the key; the name has not moved yet.
    let saved = crate::registry::worker_session(w.main.path()).unwrap();
    crate::registry::rewrite_worker_session(
        w.main.path(),
        &saved,
        "t",
        None,
        Some("t1"),
        None,
        None,
    )
    .unwrap();
    sweep_personas(w.root.path()).unwrap();
    assert!(read_personas(w.root.path(), None).of(&key).is_some());
    // And the name is only ever given to the task's key from then on.
    let live = live_personas(w.root.path()).unwrap();
    assert!(live.targets.contains(&persona_task_owner(&w.slug(), "t1")));
    assert!(!live.targets.contains(&key));

    // The link was cut short here: the record has the task, the name never moved. The next round finishes it.
    let item = read_personas(w.root.path(), None)
        .of(&key)
        .cloned()
        .unwrap();
    std::fs::write(
        w.main.path().join(".claude").join("adjutant-worker.json"),
        json!({"pid": 1, "title": "t", "task": "t1"}).to_string(),
    )
    .unwrap();
    assert_eq!(live_personas(w.root.path()).unwrap().moves.len(), 1);
    assign_live_personas(w.root.path()).unwrap();
    let read = read_personas(w.root.path(), None);
    assert_eq!(read.of(&persona_task_owner(&w.slug(), "t1")), Some(&item));
    assert!(read.of(&key).is_none());
    assert!(
        crate::registry::worker_session(w.main.path())
            .unwrap()
            .other
            .get("personaKey")
            .is_none()
    );
    // Nothing is left to move, and the name stays through the next sweep.
    assert!(live_personas(w.root.path()).unwrap().moves.is_empty());
    assert_eq!(sweep_personas(w.root.path()).unwrap(), 0);
    assert_eq!(
        read_personas(w.root.path(), None).of(&persona_task_owner(&w.slug(), "t1")),
        Some(&item)
    );
}

/// Stopping the code-review hub removes its record and keeps the session a resume reopens.
#[test]
fn the_code_review_hub_keeps_its_name_from_stop_to_resume() {
    let w = World::new();
    let review = crate::kernel::identity::REVIEW_SLUG;
    set_personas_enabled(w.root.path(), true).unwrap();
    let hub = persona_hub_owner(review);
    ensure_personas(w.root.path(), None, std::slice::from_ref(&hub)).unwrap();
    // Stopped: no record, a saved session.
    crate::registry::save_hub_session(
        w.root.path(),
        review,
        "",
        None,
        "adjutant-review",
        "sid-r",
        None,
    )
    .unwrap();
    assert_eq!(sweep_personas(w.root.path()).unwrap(), 0);
    assert!(read_personas(w.root.path(), None).of(&hub).is_some());
    // A session that cannot be read stops the sweep rather than freeing the name.
    std::fs::write(
        w.root
            .path()
            .join("sessions")
            .join(format!("{review}.json")),
        "{oops",
    )
    .unwrap();
    assert!(sweep_personas(w.root.path()).is_err());
    // Closed for good (no record, no session): the name goes.
    crate::registry::forget_hub_session(w.root.path(), review).unwrap();
    assert_eq!(sweep_personas(w.root.path()).unwrap(), 1);
}

/// A worker started before its board is registered: the key is in its session from the first write, the
/// name comes once the board is known (here by switching the mode on).
#[test]
fn a_worker_started_before_its_board_is_registered_is_named_once_the_board_is_known() {
    use crate::lifecycle::worker::{Planned, WorkerRequest, plan_launch, register_launch};
    let w = World::new();
    // The book is empty of boards at the time of the launch.
    std::fs::remove_dir_all(w.root.path().join("boards")).unwrap();
    let _cwd = RestoreCwd(std::env::current_dir().unwrap());
    let Ok(Planned::Launch(launch)) = plan_launch(&WorkerRequest {
        repo: Some("acme/widget".to_string()),
        hub: None,
        worktree: Some(w.main.path().to_string_lossy().to_string()),
        title: Some("WID-1".to_string()),
        task: None,
        prompt: None,
        resume: false,
        model: None,
    }) else {
        panic!("expected planned launch");
    };
    set_personas_enabled(w.root.path(), true).unwrap();
    register_launch(&launch).unwrap();
    let key = crate::registry::persona_owner_of_worker("acme/widget", w.main.path()).unwrap();
    assert!(key.starts_with("worker:"));
    assert!(read_personas(w.root.path(), None).of(&key).is_none());
    // The board becomes known; the next round (here the switch) names the worker.
    let slug = w.slug();
    std::fs::create_dir_all(w.root.path().join("boards")).unwrap();
    std::fs::write(
        w.root.path().join("boards").join(format!("{slug}.json")),
        json!({"main": w.main.path(), "nwo": "acme/widget", "hub": null}).to_string(),
    )
    .unwrap();
    switch_personas(w.root.path(), true).unwrap();
    assert!(read_personas(w.root.path(), None).of(&key).is_some());
}

/// A link cut short on a task that has since been cancelled: nothing to move the name to, so only
/// the old key is dropped, and the sweep that follows frees the name.
#[test]
fn a_cut_short_link_whose_task_is_cancelled_drops_its_key_and_the_name_is_freed() {
    let w = World::new();
    w.task("t1", task::Status::Cancelled);
    set_personas_enabled(w.root.path(), true).unwrap();
    save_worker_session(w.main.path(), "t", None, Some("t1"), "sid", None, None).unwrap();
    let saved = crate::registry::worker_session(w.main.path()).unwrap();
    let key = "worker:cut".to_string();
    let mut with_key = saved.clone();
    with_key.other.insert("personaKey".into(), json!(key));
    crate::registry::rewrite_worker_session(
        w.main.path(),
        &with_key,
        "t",
        None,
        Some("t1"),
        None,
        None,
    )
    .unwrap();
    std::fs::write(
        w.main.path().join(".claude").join("adjutant-worker.json"),
        json!({"pid": 1, "title": "t", "task": "t1"}).to_string(),
    )
    .unwrap();
    ensure_personas(w.root.path(), None, std::slice::from_ref(&key)).unwrap();
    let live = live_personas(w.root.path()).unwrap();
    assert!(live.moves.is_empty() && live.orphans.len() == 1);
    assign_live_personas(w.root.path()).unwrap();
    assert!(
        crate::registry::worker_session(w.main.path())
            .unwrap()
            .other
            .get("personaKey")
            .is_none()
    );
    // The item is still there until the sweep, which no longer finds its key live.
    assert!(held(w.root.path()).contains_key(&key));
    sweep_personas(w.root.path()).unwrap();
    assert!(!held(w.root.path()).contains_key(&key));
}

/// A key that cannot be dropped from one session does not keep the others from being named.
#[cfg(unix)]
#[test]
fn a_key_that_cannot_be_dropped_is_a_warning_and_the_hub_is_still_named() {
    use std::os::unix::fs::PermissionsExt;
    let w = World::new();
    w.task("t1", task::Status::Dispatched);
    set_personas_enabled(w.root.path(), true).unwrap();
    save_worker_session(w.main.path(), "t", None, Some("t1"), "sid", None, None).unwrap();
    let saved = crate::registry::worker_session(w.main.path()).unwrap();
    let mut with_key = saved.clone();
    with_key
        .other
        .insert("personaKey".into(), json!("worker:stuck"));
    crate::registry::rewrite_worker_session(
        w.main.path(),
        &with_key,
        "t",
        None,
        Some("t1"),
        None,
        None,
    )
    .unwrap();
    std::fs::write(
        w.main.path().join(".claude").join("adjutant-worker.json"),
        json!({"pid": 1, "title": "t", "task": "t1"}).to_string(),
    )
    .unwrap();
    ensure_personas(w.root.path(), None, &["worker:stuck".to_string()]).unwrap();
    // The folder cannot be written to, so the lock (and the rewrite) cannot be made.
    let claude = w.main.path().join(".claude");
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o555)).unwrap();
    let can_write = std::fs::File::create(claude.join("probe")).is_ok();
    let warnings = assign_live_personas(w.root.path());
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    if can_write {
        return; // the user is not bound by the mode: nothing to observe
    }
    let warnings = warnings.unwrap();
    assert!(!warnings.is_empty(), "{warnings:?}");
    // The move itself went through in the book, and the hub was named in the same call.
    let read = read_personas(w.root.path(), None);
    assert!(read.of(&persona_hub_owner(&w.slug())).is_some());
    assert!(read.of(&persona_task_owner(&w.slug(), "t1")).is_some());
}
