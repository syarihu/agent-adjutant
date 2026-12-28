use super::*;
use crate::registry::{
    ensure_personas, ensure_worker_persona_key, persona_hub_owner, persona_task_owner,
    read_personas, save_worker_session, set_personas_enabled,
};
use crate::task;
use serde_json::json;
use std::collections::HashSet;

/// The state directory of the sandbox: the one a launch reads and writes, so a fixture, a launch and
/// the assertions are all about one book.
struct Root(std::path::PathBuf);

impl Root {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

/// A state root with one repository's board whose checkout is a real git repository.
struct World {
    root: Root,
    main: tempfile::TempDir,
    _sandbox: crate::testing::Sandbox,
}

impl World {
    fn new() -> World {
        let sandbox = crate::testing::Sandbox::empty();
        let root = Root(sandbox.state());
        std::fs::create_dir_all(root.path()).unwrap();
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
    // Between the stop and the start of a move, or while the new one comes up.
    let restarting =
        crate::board::Restarting::claim(crate::kernel::identity::REVIEW_SLUG, "the hub").unwrap();
    assert!(live_personas(w.root.path()).unwrap().retain.contains(&hub));
    drop(restarting);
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
    assert_eq!(sweep_personas(w.root.path(), &HashSet::new()).unwrap(), 2);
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
        assert!(
            sweep_personas(w.root.path(), &HashSet::new()).is_err(),
            "{what}"
        );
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
        // A git that another test started while the process stood in the directory has the directory
        // for its own and reads it as it starts; the tempdir is removed right after this drop, so give
        // that a moment first or it fails with "Unable to read current working directory".
        std::thread::sleep(std::time::Duration::from_millis(150));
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
        agent: None,
        agent_from_record: false,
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
    assert_eq!(
        sweep_personas(&launch.ctx.state, &HashSet::new()).unwrap(),
        0
    );
    assert!(held(&launch.ctx.state).is_empty());
}

/// A link writes the task into the saved session first and moves the name second. A sweep that
/// lands between the two (or a link that is cut short) frees the old key, and the task is then given
/// a name of its own: the session's name may change, and nothing is left holding the old one.
#[test]
fn a_sweep_between_a_links_session_rewrite_and_its_rekey_frees_the_old_key_and_the_task_is_named_anew()
 {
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
    let task_owner = persona_task_owner(&w.slug(), "t1");
    let live = live_personas(w.root.path()).unwrap();
    assert!(!live.retain.contains(&key));
    assert!(live.targets.contains(&task_owner) && !live.targets.contains(&key));
    sweep_personas(w.root.path(), &HashSet::new()).unwrap();
    assert!(!held(w.root.path()).contains_key(&key));
    assign_live_personas(w.root.path()).unwrap();
    assert!(read_personas(w.root.path(), None).of(&task_owner).is_some());
    // The key is held by nothing, and the sweep that follows keeps the task's name.
    assert_eq!(sweep_personas(w.root.path(), &HashSet::new()).unwrap(), 0);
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
    assert_eq!(sweep_personas(w.root.path(), &HashSet::new()).unwrap(), 0);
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
    assert!(sweep_personas(w.root.path(), &HashSet::new()).is_err());
    // Closed for good (no record, no session): the name goes.
    crate::registry::forget_hub_session(w.root.path(), review).unwrap();
    assert_eq!(sweep_personas(w.root.path(), &HashSet::new()).unwrap(), 1);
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
        agent: None,
        agent_from_record: false,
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

/// `adj worker --resume --task T` on a worker that has a name as a taskless one: the session says
/// the task too, the name moves to it, and a sweep leaves only the task's key holding the item.
#[test]
fn resuming_a_named_taskless_worker_on_a_task_moves_its_name_to_the_task() {
    use crate::lifecycle::worker::{Planned, WorkerRequest, plan_launch, register_launch};
    let w = World::new();
    w.task("t1", task::Status::Dispatched);
    set_personas_enabled(w.root.path(), true).unwrap();
    save_worker_session(w.main.path(), "t", None, None, "sid", None, None).unwrap();
    let key = ensure_worker_persona_key(w.main.path()).unwrap().unwrap();
    ensure_personas(w.root.path(), None, std::slice::from_ref(&key)).unwrap();
    let item = read_personas(w.root.path(), None)
        .of(&key)
        .cloned()
        .unwrap();
    let _cwd = RestoreCwd(std::env::current_dir().unwrap());
    let Ok(Planned::Launch(launch)) = plan_launch(&WorkerRequest {
        repo: Some("acme/widget".to_string()),
        hub: None,
        worktree: Some(w.main.path().to_string_lossy().to_string()),
        title: Some("t".to_string()),
        task: Some("t1".to_string()),
        prompt: None,
        resume: true,
        model: None,
        agent: None,
        agent_from_record: false,
    }) else {
        panic!("expected planned launch");
    };
    assert_eq!(launch.ctx.state, w.root.path());
    let registered = register_launch(&launch).unwrap();
    assert!(registered.persona.is_none(), "{:?}", registered.persona);
    assert_eq!(
        crate::registry::worker_session(w.main.path())
            .unwrap()
            .task
            .as_deref(),
        Some("t1")
    );
    sweep_personas(w.root.path(), &HashSet::new()).unwrap();
    let read = read_personas(w.root.path(), None);
    assert_eq!(read.of(&persona_task_owner(&w.slug(), "t1")), Some(&item));
    assert!(read.of(&key).is_none());
    // One item for the worker, one for the hub: the task did not get a second.
    let on_task = held(w.root.path())
        .values()
        .filter(|v| v.as_str() == Some(item.key.as_str()))
        .count();
    assert_eq!(on_task, 1);
}

fn custom_world() -> (tempfile::TempDir, World) {
    let dir = tempfile::tempdir().unwrap();
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(&[0; 16]);
    std::fs::write(dir.path().join("01.png"), &png).unwrap();
    std::fs::write(
        dir.path().join("personas.json"),
        json!([{"file": "01.png", "id": "kuri", "name": "くり"}]).to_string(),
    )
    .unwrap();

    let sandbox = crate::testing::Sandbox::new(&json!({"personaDir": dir.path()}).to_string());
    let root = Root(sandbox.state());
    std::fs::create_dir_all(root.path()).unwrap();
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
    (
        dir,
        World {
            root,
            main,
            _sandbox: sandbox,
        },
    )
}

#[test]
fn record_task_personas_writes_custom_key_and_it_survives_done_and_sweep() {
    let (dir, w) = custom_world();
    let slug = w.slug();

    w.task("t1", task::Status::Dispatched);
    set_personas_enabled(w.root.path(), true).unwrap();
    let owner = persona_task_owner(&slug, "t1");
    ensure_personas(
        w.root.path(),
        dir.path().to_str(),
        std::slice::from_ref(&owner),
    )
    .unwrap();

    assert_eq!(
        record_task_personas(w.root.path()).unwrap(),
        Recorded::default()
    );
    assert_eq!(
        record_task_personas(w.root.path()).unwrap(),
        Recorded::default()
    );
    assert_eq!(
        task::get(w.root.path(), &slug, "t1").unwrap().personas,
        vec!["kuri"]
    );

    // Mark the task done and sweep: the live assignment is freed, while the recorded persona stays.
    let mut done = task::get(w.root.path(), &slug, "t1").unwrap();
    done.status = task::Status::Done;
    std::fs::write(
        w.root.path().join("tasks").join(&slug).join("t1.json"),
        serde_json::to_string(&done).unwrap(),
    )
    .unwrap();
    assert_eq!(sweep_personas(w.root.path(), &HashSet::new()).unwrap(), 1);
    assert!(
        read_personas(w.root.path(), dir.path().to_str())
            .of(&owner)
            .is_none()
    );
    assert_eq!(
        task::get(w.root.path(), &slug, "t1").unwrap().personas,
        vec!["kuri"]
    );
}

#[test]
fn a_sweep_keeps_owners_passed_in_keep() {
    let w = World::new();
    w.task("done-kept", task::Status::Done);
    w.task("done-freed", task::Status::Done);
    set_personas_enabled(w.root.path(), true).unwrap();
    let slug = w.slug();
    let kept = persona_task_owner(&slug, "done-kept");
    let freed = persona_task_owner(&slug, "done-freed");
    ensure_personas(w.root.path(), None, &[kept.clone(), freed.clone()]).unwrap();
    let keep = HashSet::from([kept.clone()]);
    assert_eq!(sweep_personas(w.root.path(), &keep).unwrap(), 1);
    let read = read_personas(w.root.path(), None);
    assert!(read.of(&kept).is_some());
    assert!(read.of(&freed).is_none());
}

#[test]
fn a_round_keeps_a_done_tasks_assignment_when_the_persona_folder_cannot_be_read() {
    let (dir, w) = custom_world();
    let slug = w.slug();
    w.task("t1", task::Status::Done);
    set_personas_enabled(w.root.path(), true).unwrap();
    let owner = persona_task_owner(&slug, "t1");
    ensure_personas(
        w.root.path(),
        dir.path().to_str(),
        std::slice::from_ref(&owner),
    )
    .unwrap();

    // Remove the persona folder so recording cannot read it: the round must skip the sweep and
    // keep the unrecorded assignment.
    drop(dir);
    assert_eq!(
        crate::board::jobs::personas::round(w.root.path()),
        crate::board::jobs::personas::Round::Done
    );
    assert_eq!(
        held(w.root.path()).get(&owner).and_then(|v| v.as_str()),
        Some("file:01.png")
    );
    assert!(
        task::get(w.root.path(), &slug, "t1")
            .unwrap()
            .personas
            .is_empty()
    );
}

#[test]
fn a_round_frees_the_assignment_of_a_task_whose_record_is_missing() {
    let (dir, w) = custom_world();
    let slug = w.slug();
    set_personas_enabled(w.root.path(), true).unwrap();
    let owner = persona_task_owner(&slug, "gone");
    ensure_personas(
        w.root.path(),
        dir.path().to_str(),
        std::slice::from_ref(&owner),
    )
    .unwrap();

    assert_eq!(
        record_task_personas(w.root.path()).unwrap(),
        Recorded::default()
    );
    assert_eq!(
        crate::board::jobs::personas::round(w.root.path()),
        crate::board::jobs::personas::Round::Done
    );
    assert!(!held(w.root.path()).contains_key(&owner));
}
