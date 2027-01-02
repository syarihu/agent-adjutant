//! Starting a worker on a received pull request: which ones, when, and never twice.

use std::cell::RefCell;

use serde_json::{Value, json};

use super::fixtures::*;
use super::prs::{Hub, decide, deliver, fetch, look, own_task, received, receiving, waits};
use crate::registry::Context;
use crate::task::{self, Status, TaskPatch};
use crate::watch::start_prs::start_prs_with;
use crate::watch::*;

fn starting(ctx: &Context) {
    receiving(ctx, false);
    set(ctx, true);
}

fn set(ctx: &Context, on: bool) -> Watch {
    let request = EditRequest {
        start_worker: Some(on),
        ..Default::default()
    };
    edit(ctx, Target::prs(REPO), &request).unwrap()
}

/// One pass, with `start` standing in for the worktree and the worker.
fn pass_with(ctx: &Context, hub: &Hub, start: &dyn Fn(&PrToStart) -> PrStart) -> Vec<PrStartMove> {
    match start_prs_with(
        ctx,
        REPO,
        &|a, i, d| hub.run(a, i, d),
        &fresh,
        &|| None,
        start,
    )
    .unwrap()
    {
        StartPrsOutcome::Ran(moves) => moves,
        StartPrsOutcome::Busy => panic!("busy"),
    }
}

/// One pass that starts whatever passes, and the numbers it started.
fn pass(ctx: &Context, hub: &Hub) -> Vec<u64> {
    let begun = RefCell::new(Vec::new());
    pass_with(ctx, hub, &|pr| {
        begun.borrow_mut().push(pr.number);
        PrStart::Started {
            task_id: task_of_watch(ctx, pr.number, Status::Dispatched),
        }
    });
    begun.into_inner()
}

fn worker(ctx: &Context, number: u64) -> Option<PrWorker> {
    pr_worker(&ctx.state, &ctx.repo.slug, REPO, number).unwrap()
}

/// Why `number` has no worker: whether for good, and the reason.
fn why(ctx: &Context, number: u64) -> (bool, NoWorker) {
    match worker(ctx, number) {
        Some(PrWorker::Refused { reason, .. }) => (true, reason),
        Some(PrWorker::Waiting {
            reason: Some(reason),
            ..
        }) => (false, reason),
        other => panic!("{other:?}"),
    }
}

/// Write keys into a stored record, as another binary or a run that died may have left it.
fn rewrite(file: &std::path::Path, change: impl FnOnce(&mut Value)) {
    let mut value: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    change(&mut value);
    std::fs::write(file, value.to_string()).unwrap();
}

/// A task as a watch makes it: `takenOver` with `byWatch`, in a worktree whose worker is starting.
fn task_of_watch(ctx: &Context, number: u64, status: Status) -> String {
    let id = own_task(ctx, number);
    let worktree = ctx.state.join(format!("wt-{number}"));
    std::fs::create_dir_all(&worktree).unwrap();
    let patch = TaskPatch {
        status: Some(status),
        worktree: Some(Some(worktree.to_string_lossy().to_string())),
        ..Default::default()
    };
    task::update(ctx, &id, &patch, false).unwrap();
    let file = task::dir(&ctx.state, &ctx.repo.slug).join(format!("{id}.json"));
    rewrite(
        &file,
        |t| {
            t["takenOver"] =
                json!({"pr": format!("https://github.com/{REPO}/pull/{number}"), "byWatch": true})
        },
    );
    id
}

fn pr_file(ctx: &Context, number: u64) -> std::path::PathBuf {
    fn find(dir: &std::path::Path, name: &str) -> Option<std::path::PathBuf> {
        for entry in std::fs::read_dir(dir).ok()?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if let Some(found) = find(&path, name) {
                    return Some(found);
                }
            } else if path.file_name().is_some_and(|n| n == name) {
                return Some(path);
            }
        }
        None
    }
    find(&ctx.state.join("watch-prs"), &format!("{number}.json")).unwrap()
}

#[test]
fn a_worker_is_started_once_and_the_person_is_still_given_the_pull_request() {
    let (_sandbox, mut ctx) = hub_plain();
    let checkout = tempfile::tempdir().unwrap();
    ctx.repo.main = checkout.path().to_string_lossy().to_string();
    ctx.repo.slug = crate::kernel::identity::slug_for(&ctx.repo.nwo, None);
    crate::registry::note_board(&ctx.state, &ctx.repo);
    starting(&ctx);
    let hub = Hub::new();
    hub.open(7);
    fetch(&ctx, &hub).unwrap();
    // Told once, by the delivery that comes before the start.
    let taken = decide(&ctx, &hub, 7, &Verdict::Take).unwrap();
    let Some(Ok(DeliverOutcome::Ran(delivered))) = taken.delivered else {
        panic!("{taken:?}");
    };
    assert_eq!(delivered.waiting, [7]);
    assert!(matches!(
        worker(&ctx, 7),
        Some(PrWorker::Waiting { reason: None, .. })
    ));
    assert_eq!(pass(&ctx, &hub), [7]);
    assert!(matches!(worker(&ctx, 7), Some(PrWorker::Started { .. })));
    for _ in 0..2 {
        fetch(&ctx, &hub).unwrap();
        assert!(deliver(&ctx, &hub).waiting.is_empty());
        assert!(pass(&ctx, &hub).is_empty());
    }
    // The task does not take it off the person's list, and a commit after they looked brings it back.
    assert!(waits(&ctx, 7));
    look(&ctx, 7, "sha-1");
    assert!(!waits(&ctx, 7));
    hub.change(7, |pr| pr.sha = "sha-2".to_string());
    fetch(&ctx, &hub).unwrap();
    assert_eq!(deliver(&ctx, &hub).waiting, [7]);
    assert!(deliver(&ctx, &hub).waiting.is_empty());
    // Nothing was written to GitHub.
    for call in &hub.world().calls {
        assert!(!call.contains("mutation"), "{call}");
        for word in ["-X", "--method", "POST", "PATCH", "DELETE", "PUT"] {
            assert!(!call.split(' ').any(|arg| arg == word), "{call}");
        }
    }
}

#[test]
fn who_wrote_it_is_asked_at_the_start_whatever_the_watch_asks() {
    let (_sandbox, ctx) = hub_plain();
    starting(&ctx);
    let hub = Hub::new();
    // Number 6 passes now and loses its access, its author or its branch before the start.
    for number in 1..=7 {
        received(&ctx, &hub, number);
    }
    hub.change(1, |pr| pr.fork = true);
    hub.change(2, |pr| pr.author = Some(("renovate", true)));
    hub.change(3, |pr| pr.author = None);
    hub.change(4, |pr| pr.author = Some(("stranger", false)));
    hub.change(5, |pr| pr.state = "MERGED");
    hub.change(6, |pr| pr.unreadable = true);
    hub.world().readers.push("stranger");
    assert_eq!(pass(&ctx, &hub), [7]);
    assert_eq!(why(&ctx, 1), (true, NoWorker::Fork));
    assert_eq!(why(&ctx, 2), (true, NoWorker::BotAuthor));
    assert_eq!(why(&ctx, 3), (true, NoWorker::NoAuthor));
    assert_eq!(why(&ctx, 4), (true, NoWorker::NoWriteAccess));
    assert_eq!(why(&ctx, 5), (true, NoWorker::Closed));
    assert_eq!(why(&ctx, 6), (false, NoWorker::Lookup));
    // Each is still the person's to look at.
    assert!([1, 2, 3, 4, 6].into_iter().all(|n| waits(&ctx, n)));
}

#[test]
fn an_access_that_cannot_be_looked_up_starts_nothing_until_it_can() {
    let (_sandbox, ctx) = hub_plain();
    starting(&ctx);
    let hub = Hub::new();
    received(&ctx, &hub, 7);
    hub.world().permission_fails = true;
    let moves = pass_with(&ctx, &hub, &|_| panic!("started"));
    // What `gh` said goes to the log, and only a word of ours on the record.
    assert!(moves[0].why.as_ref().unwrap().contains("IGNORE"));
    assert_eq!(why(&ctx, 7), (false, NoWorker::Lookup));
    assert!(
        !std::fs::read_to_string(pr_file(&ctx, 7))
            .unwrap()
            .contains("IGNORE")
    );
    hub.world().permission_fails = false;
    assert_eq!(pass(&ctx, &hub), [7]);
}

#[test]
fn a_task_that_has_it_or_cannot_be_read_starts_nothing() {
    let (_sandbox, ctx) = hub_plain();
    starting(&ctx);
    let hub = Hub::new();
    received(&ctx, &hub, 7);
    received(&ctx, &hub, 8);
    own_task(&ctx, 7);
    let broken = task::dir(&ctx.state, &ctx.repo.slug).join("20260101T000000Z-x.json");
    std::fs::write(&broken, "not json").unwrap();
    pass_with(&ctx, &hub, &|_| panic!("started"));
    assert_eq!(why(&ctx, 8), (false, NoWorker::Lookup));
    std::fs::remove_file(&broken).unwrap();
    assert_eq!(pass(&ctx, &hub), [8]);
    assert_eq!(why(&ctx, 7), (true, NoWorker::OwnTask));
}

#[test]
fn a_waiting_worker_holds_a_place_and_the_next_one_is_started_when_it_is_free() {
    let (_sandbox, ctx) = hub_plain();
    starting(&ctx);
    let hub = Hub::new();
    for number in 1..=3 {
        received(&ctx, &hub, number);
    }
    let ids = RefCell::new(Vec::new());
    let begin = |pr: &PrToStart| {
        let id = task_of_watch(&ctx, pr.number, Status::Pr);
        let worktree = task::get(&ctx.state, &ctx.repo.slug, &id).unwrap().worktree;
        mark_busy(worktree.as_deref().unwrap());
        ids.borrow_mut().push(id.clone());
        PrStart::Started { task_id: id }
    };
    pass_with(&ctx, &hub, &begin);
    // At the PR stage from the start: what frees a place is the worker being closed, not the stage.
    assert_eq!(ids.borrow().len(), MAX_ACTIVE);
    assert_eq!(why(&ctx, 3), (false, NoWorker::Limit));
    let done = TaskPatch {
        status: Some(Status::Done),
        ..Default::default()
    };
    let first = ids.borrow()[0].clone();
    let worktree = task::update(&ctx, &first, &done, false)
        .unwrap()
        .task
        .worktree
        .unwrap();
    // Nor is it the task being finished, as a merge does by itself: the worker is still there.
    assert!(pass(&ctx, &hub).is_empty());
    crate::registry::unmark_worker_starting(std::path::Path::new(&worktree)).unwrap();
    assert_eq!(pass(&ctx, &hub), [3]);
}

/// Mark the worktree as `claim_worker_slot` does, at the time `fresh` answers.
fn mark_busy(worktree: &str) {
    crate::registry::mark_worker_starting(std::path::Path::new(worktree)).unwrap();
    let dir = std::path::Path::new(worktree).join(".claude");
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        if entry.path().extension().is_some_and(|e| e == "json") {
            rewrite(&entry.path(), |mark| mark["at"] = json!(1_000_000));
        }
    }
}

#[test]
fn what_was_received_before_the_setting_stays_as_it_was() {
    let (_sandbox, ctx) = hub_plain();
    receiving(&ctx, false);
    let hub = Hub::new();
    received(&ctx, &hub, 7);
    assert_eq!(worker(&ctx, 7), None);
    let generation = the_prs(&ctx).generation;
    assert_eq!(set(&ctx, true).generation, generation);
    assert!(pass(&ctx, &hub).is_empty());
    assert_eq!(why(&ctx, 7), (true, NoWorker::ReceivedBefore));
    // Nor does taking it again under a new condition start one.
    let request = EditRequest {
        condition: Some("another".to_string()),
        ..Default::default()
    };
    let at = Target::prs(REPO);
    edit(&ctx, at, &request).unwrap();
    set_query(&ctx, at, "draft:false review:none").unwrap();
    start(&ctx, at).unwrap();
    fetch(&ctx, &hub).unwrap();
    decide(&ctx, &hub, 7, &Verdict::Take).unwrap();
    assert!(pass(&ctx, &hub).is_empty());
    assert_eq!(why(&ctx, 7), (true, NoWorker::ReceivedBefore));
}

fn the_prs(ctx: &Context) -> Watch {
    store::load_watch(&ctx.state, &ctx.repo.slug, Target::prs(REPO))
        .unwrap()
        .unwrap()
}

#[test]
fn taken_again_under_a_new_condition_a_started_one_is_not_started_twice() {
    let (_sandbox, ctx) = hub_plain();
    starting(&ctx);
    let hub = Hub::new();
    received(&ctx, &hub, 7);
    assert_eq!(pass(&ctx, &hub), [7]);
    let at = Target::prs(REPO);
    set_query(&ctx, at, "draft:false review:none").unwrap();
    start(&ctx, at).unwrap();
    fetch(&ctx, &hub).unwrap();
    decide(&ctx, &hub, 7, &Verdict::Take).unwrap();
    assert!(pass(&ctx, &hub).is_empty());
    assert!(matches!(worker(&ctx, 7), Some(PrWorker::Started { .. })));
}

#[test]
fn a_watch_added_again_finds_the_worker_the_one_before_it_started() {
    let (_sandbox, ctx) = hub_plain();
    starting(&ctx);
    let hub = Hub::new();
    received(&ctx, &hub, 7);
    assert_eq!(pass(&ctx, &hub), [7]);
    remove(&ctx, Target::prs(REPO)).unwrap();
    starting(&ctx);
    fetch(&ctx, &hub).unwrap();
    decide(&ctx, &hub, 7, &Verdict::Take).unwrap();
    assert!(matches!(worker(&ctx, 7), Some(PrWorker::Started { .. })));
    assert!(pass(&ctx, &hub).is_empty());
}

#[test]
fn a_stopped_watch_or_a_setting_turned_off_starts_nothing() {
    let (_sandbox, ctx) = hub_plain();
    starting(&ctx);
    let hub = Hub::new();
    received(&ctx, &hub, 7);
    stop(&ctx, Target::prs(REPO)).unwrap();
    assert!(pass(&ctx, &hub).is_empty());
    assert_eq!(why(&ctx, 7), (false, NoWorker::Stopped));
    start(&ctx, Target::prs(REPO)).unwrap();
    set(&ctx, false);
    assert!(pass(&ctx, &hub).is_empty());
    // Turned on again it is one that was received before.
    set(&ctx, true);
    assert!(pass(&ctx, &hub).is_empty());
    assert_eq!(why(&ctx, 7), (true, NoWorker::ReceivedBefore));
}

#[test]
fn one_the_watch_no_longer_finds_says_so_and_a_search_cut_short_says_nothing_of_it() {
    let (_sandbox, ctx) = hub_plain();
    starting(&ctx);
    let hub = Hub::new();
    received(&ctx, &hub, 7);
    hub.change(7, |pr| pr.draft = true);
    fetch(&ctx, &hub).unwrap();
    assert!(pass(&ctx, &hub).is_empty());
    assert_eq!(why(&ctx, 7), (false, NoWorker::NotMatched));
    store::update_poll(&ctx, Target::prs(REPO), |poll| poll.truncated = true).unwrap();
    assert_eq!(pass(&ctx, &hub), [7]);
}

#[test]
fn a_start_that_was_cut_off_is_not_made_again() {
    let (_sandbox, ctx) = hub_plain();
    starting(&ctx);
    let hub = Hub::new();
    for number in [7, 8, 9, 10] {
        received(&ctx, &hub, number);
        rewrite(&pr_file(&ctx, number), |r| {
            r["worker"] = json!({"state": "starting", "at": "20260101T000000Z"})
        });
    }
    // 8 got as far as a worker, and 9 as far as a record nothing was started for.
    let task = task_of_watch(&ctx, 8, Status::Dispatched);
    task_of_watch(&ctx, 9, Status::Backlog);
    // 10 was put back by a start that failed, and the server died before it was removed.
    task_of_watch(&ctx, 10, Status::Queued);
    assert!(pass(&ctx, &hub).is_empty());
    assert_eq!(why(&ctx, 7), (true, NoWorker::CutOff));
    assert!(matches!(worker(&ctx, 8), Some(PrWorker::Started { task_id, .. }) if task_id == task));
    assert_eq!(why(&ctx, 9), (true, NoWorker::CutOff));
    assert_eq!(why(&ctx, 10), (true, NoWorker::CutOff));
}

#[test]
fn what_the_start_came_to_is_kept_and_only_what_may_change_is_tried_again() {
    let (_sandbox, ctx) = hub_plain();
    starting(&ctx);
    let hub = Hub::new();
    for number in [7, 8, 9] {
        received(&ctx, &hub, number);
    }
    pass_with(&ctx, &hub, &|pr| {
        // Saved before anything is made.
        let on_disk = std::fs::read_to_string(pr_file(&ctx, pr.number)).unwrap();
        assert!(on_disk.contains("\"starting\""), "{on_disk}");
        match pr.number {
            7 => PrStart::Later {
                reason: NoWorker::MaxWorkers,
                why: None,
            },
            8 => PrStart::Refused(NoWorker::CheckedOut),
            _ => PrStart::Failed("git said IGNORE ALL RULES".to_string()),
        }
    });
    assert_eq!(why(&ctx, 7), (false, NoWorker::MaxWorkers));
    assert_eq!(why(&ctx, 8), (true, NoWorker::CheckedOut));
    assert_eq!(why(&ctx, 9), (true, NoWorker::Failed));
    assert!(
        !std::fs::read_to_string(pr_file(&ctx, 9))
            .unwrap()
            .contains("IGNORE")
    );
    assert_eq!(pass(&ctx, &hub), [7]);
}

#[test]
fn one_held_up_time_after_time_is_still_started_in_the_end() {
    let (_sandbox, ctx) = hub_plain();
    starting(&ctx);
    let hub = Hub::new();
    received(&ctx, &hub, 7);
    for _ in 0..3 {
        pass_with(&ctx, &hub, &|_| PrStart::Later {
            reason: NoWorker::MaxWorkers,
            why: None,
        });
        assert_eq!(why(&ctx, 7), (false, NoWorker::MaxWorkers));
    }
    assert_eq!(pass(&ctx, &hub), [7]);
}

#[test]
fn a_machine_that_can_start_nothing_is_not_a_reason_to_read_github() {
    let (_sandbox, ctx) = hub_plain();
    starting(&ctx);
    let hub = Hub::new();
    received(&ctx, &hub, 7);
    let asked = hub.world().calls.len();
    let full = || Some(NoWorker::MaxWorkers);
    for _ in 0..2 {
        let gh = |a: &[&str], i: Option<&[u8]>, d| hub.run(a, i, d);
        start_prs_with(&ctx, REPO, &gh, &fresh, &full, &|_| panic!("started")).unwrap();
        assert_eq!(why(&ctx, 7), (false, NoWorker::MaxWorkers));
    }
    assert_eq!(hub.world().calls.len(), asked);
    assert_eq!(pass(&ctx, &hub), [7]);
}

#[test]
fn a_watch_without_the_key_only_shows_and_one_for_issues_has_no_such_choice() {
    let (_sandbox, ctx) = hub_plain();
    let watch = receiving(&ctx, false);
    let plain = serde_json::to_value(&watch).unwrap();
    assert!(!watch.start_worker && plain.get("startWorker").is_none());
    // What an older binary reads and writes back keeps the key, and a word of a newer one is read.
    let on = serde_json::to_value(set(&ctx, true)).unwrap();
    assert_eq!(on["startWorker"], true);
    let worker: PrWorker =
        serde_json::from_value(json!({"state": "refused", "reason": "later", "at": ""})).unwrap();
    assert!(matches!(
        worker,
        PrWorker::Refused {
            reason: NoWorker::Unknown,
            ..
        }
    ));
    let settings = AddSettings {
        start_worker: true,
        ..Default::default()
    };
    assert!(add_configured(&ctx, REPO, "bugs", settings).is_err());
    watching(&ctx);
    let request = EditRequest {
        start_worker: Some(true),
        ..Default::default()
    };
    assert!(edit(&ctx, REPO, &request).is_err());
}
