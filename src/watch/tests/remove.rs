//! Removing a watch and its records.

use serde_json::{Value, json};

use super::fake::*;
use super::fixtures::*;
use crate::registry::Context;
use crate::task::Status;
use crate::watch::decide::{Verdict, decide_with};
use crate::watch::*;

/// Every file under `dir`, relative to it.
fn files_under(dir: &std::path::Path) -> Vec<String> {
    fn walk(base: &std::path::Path, dir: &std::path::Path, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(base, &path, out);
            } else {
                out.push(path.strip_prefix(base).unwrap().display().to_string());
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

#[test]
fn removing_a_running_watch_stops_it_and_deletes_it_with_its_records() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    assert!(the_watch(&ctx).running);

    let done = removed(remove(&ctx, "Acme/Widget").unwrap());
    assert_eq!(done.repo, REPO);
    assert!(done.open_tasks.is_empty() && done.claimed_not_started.is_empty());
    assert!(
        store::load_watch(&ctx.state, &ctx.repo.slug, REPO)
            .unwrap()
            .is_none()
    );
    assert!(list(&ctx.state, &ctx.repo.slug).unwrap().is_empty());
    assert!(
        store::list_issues(&ctx.state, &ctx.repo.slug, REPO)
            .unwrap()
            .is_empty()
    );
    assert!(
        store::load_poll(&ctx.state, &ctx.repo.slug, REPO)
            .unwrap()
            .is_none()
    );
    // Only the mark and the lock files are left.
    for file in files_under(&watch_dir(&ctx)) {
        assert!(
            file == "generation.json" || file.ends_with(".lock"),
            "left behind: {file}"
        );
    }
    // Nothing is left to remove, and nothing can be fetched.
    assert!(remove(&ctx, REPO).unwrap_err().contains("is not watched"));
    assert!(
        fetch_it(&ctx, &fake)
            .unwrap_err()
            .contains("is not watched")
    );
}

#[test]
fn removing_a_watch_that_was_never_there_makes_no_directory() {
    let (_sandbox, ctx) = hub_plain();
    assert!(remove(&ctx, REPO).unwrap_err().contains("is not watched"));
    assert!(!watch_dir(&ctx).exists());
    let fake = Fake::new();
    assert!(
        fetch_it(&ctx, &fake)
            .unwrap_err()
            .contains("is not watched")
    );
    assert!(!watch_dir(&ctx).exists());
}

#[test]
fn a_watch_whose_repository_is_no_longer_watchable_can_be_removed() {
    let (_sandbox, ctx) = hub_plain();
    let mut gone = add(&ctx, REPO, "crashes", false, false).unwrap();
    store::remove_watch(&ctx, REPO, None).unwrap();
    gone.repo = "other/repo".to_string();
    store::create_watch(&ctx, &gone).unwrap();
    assert!(start(&ctx, "other/repo").is_err());
    let done = removed(remove(&ctx, "other/repo").unwrap());
    assert_eq!(done.repo, "other/repo");
    assert!(list(&ctx.state, &ctx.repo.slug).unwrap().is_empty());
}

#[test]
fn a_watch_record_that_cannot_be_read_can_be_removed_and_re_added_above_any_generation() {
    let (_sandbox, ctx) = hub_plain();
    let had = watching(&ctx).generation;
    std::fs::write(watch_dir(&ctx).join("watch.json"), "{ not json").unwrap();
    assert!(list(&ctx.state, &ctx.repo.slug).is_err());
    removed(remove(&ctx, REPO).unwrap());
    assert!(list(&ctx.state, &ctx.repo.slug).unwrap().is_empty());
    let again = add(&ctx, REPO, "crashes", false, false).unwrap();
    // The generation that was lost cannot be repeated: the mark kept it.
    assert!(again.generation > had, "{} vs {had}", again.generation);
}

#[test]
fn a_directory_without_a_mark_falls_back_to_the_clock_for_a_watch_that_cannot_be_read() {
    let (_sandbox, ctx) = hub_plain();
    watching(&ctx);
    // What an older binary left: no mark.
    std::fs::remove_file(watch_dir(&ctx).join("generation.json")).unwrap();
    std::fs::write(watch_dir(&ctx).join("watch.json"), "{ not json").unwrap();
    removed(remove(&ctx, REPO).unwrap());
    let again = add(&ctx, REPO, "crashes", false, false).unwrap();
    assert!(again.generation > 1_000_000_000, "{}", again.generation);
}

/// Say that the watch started the task of an issue, as `advance` leaves the record.
fn started_as(ctx: &Context, number: u64) {
    let url = format!("https://github.com/acme/widget/issues/{number}");
    let id = picked_up_tasks(ctx)
        .into_iter()
        .find(|t| t.issue_url.as_deref() == Some(url.as_str()))
        .unwrap()
        .id;
    store::with_issue(ctx, REPO, number, |old| {
        let mut record = old.unwrap();
        record.decision = Decision::Started {
            task_id: id.clone(),
            at: stamp(),
        };
        Ok(Some(record))
    })
    .unwrap();
}

#[test]
fn open_picked_up_tasks_of_this_watch_stay_and_are_reported_and_no_others() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    for n in [7, 8, 9] {
        fake.add_issue(n, user("alice"));
    }
    fetch_it(&ctx, &fake).unwrap();
    picked_up_at(&ctx, 7, Status::Backlog);
    picked_up_at(&ctx, 8, Status::Done);
    picked_up_at(&ctx, 9, Status::Pr);
    // A task an earlier watch of the repository made: no record of this watch names it.
    picked_up_at(&ctx, 20, Status::Backlog);
    for n in [7, 8, 9] {
        take(&ctx, n);
        started_as(&ctx, n);
    }
    let before = picked_up_tasks(&ctx).len();
    let done = removed(remove(&ctx, REPO).unwrap());
    let mut numbers: Vec<Option<u64>> = done.open_tasks.iter().map(|t| t.number).collect();
    numbers.sort();
    assert_eq!(numbers, vec![Some(7), Some(9)]);
    assert_eq!(picked_up_tasks(&ctx).len(), before);

    // Added again, the new watch has none of them as its own.
    watching(&ctx);
    let done = removed(remove(&ctx, REPO).unwrap());
    assert!(done.open_tasks.is_empty());
}

#[test]
fn a_removal_that_finds_no_watch_record_clears_leftovers_above_the_old_mark_and_not_for_a_page() {
    let (_sandbox, ctx) = hub_plain();
    let watch = add(&ctx, REPO, "crashes", false, false).unwrap();
    removed(remove(&ctx, REPO).unwrap());
    let again = add(&ctx, REPO, "crashes", false, false).unwrap();
    assert!(again.generation > watch.generation);
    // The watch's own record is lost, its records are left, and the mark is below the generation it had.
    std::fs::remove_file(watch_dir(&ctx).join("watch.json")).unwrap();
    std::fs::create_dir_all(watch_dir(&ctx).join("issues")).unwrap();
    std::fs::write(watch_dir(&ctx).join("issues").join("3.json"), "{}").unwrap();
    // A page's removal names a watch that is not there: refused, and nothing is swept.
    let refused = remove::remove_shown(&ctx, REPO, &again.nonce).unwrap_err();
    assert!(refused.contains("is not watched"), "{refused}");
    assert!(watch_dir(&ctx).join("issues").join("3.json").exists());
    removed(remove(&ctx, REPO).unwrap());
    assert!(!watch_dir(&ctx).join("issues").join("3.json").exists());
    assert!(add(&ctx, REPO, "crashes", false, false).unwrap().generation > again.generation);
}

#[test]
fn issues_claimed_and_not_started_are_reported() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    for n in 1..=4 {
        fake.add_issue(n, user("alice"));
    }
    fetch_it(&ctx, &fake).unwrap();
    for n in 1..=4 {
        take(&ctx, n);
    }
    // #1 has our claim posted, #2 is being started, #3 has a task, #4 was only taken.
    claiming(&ctx, 1);
    store::with_issue(&ctx, REPO, 2, |old| {
        let mut record = old.unwrap();
        record.decision = Decision::Starting { at: stamp() };
        Ok(Some(record))
    })
    .unwrap();
    claiming(&ctx, 3);
    store::with_issue(&ctx, REPO, 3, |old| {
        let mut record = old.unwrap();
        record.decision = Decision::Started {
            task_id: "t".to_string(),
            at: stamp(),
        };
        Ok(Some(record))
    })
    .unwrap();
    let done = removed(remove(&ctx, REPO).unwrap());
    assert_eq!(done.claimed_not_started, vec![1, 2]);
}

#[test]
fn a_watch_added_again_has_none_of_the_old_records_and_a_higher_generation() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    let old = watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    let old_generation = record(&ctx, 1).generation;
    let old_updated_at = record(&ctx, 1).updated_at.unwrap();
    removed(remove(&ctx, REPO).unwrap());
    // What a write outside the locks puts back while a removal runs is cleared by the next add.
    std::fs::write(watch_dir(&ctx).join("poll.json"), "{}").unwrap();

    let again = add(&ctx, REPO, "crashes", false, false).unwrap();
    assert!(again.generation > old.generation, "{}", again.generation);
    assert_eq!(the_watch(&ctx).generation, again.generation);
    assert_ne!(again.nonce, old.nonce);
    assert!(
        store::list_issues(&ctx.state, &ctx.repo.slug, REPO)
            .unwrap()
            .is_empty()
    );
    assert!(
        store::load_poll(&ctx.state, &ctx.repo.slug, REPO)
            .unwrap()
            .is_none()
    );
    // The mark stays: the next removal raises it.
    assert!(watch_dir(&ctx).join("generation.json").exists());

    // The hub's answer for the old watch matches nothing of the new one.
    set_query(&ctx, REPO, "label:bug").unwrap();
    start(&ctx, REPO).unwrap();
    fetch_it(&ctx, &fake).unwrap();
    let error = decide_with(
        &ctx,
        REPO,
        1,
        &old_updated_at,
        old_generation,
        &Verdict::Take,
        &|a, i, d| fake.run(a, i, d),
        &fresh,
    )
    .unwrap_err();
    assert!(error.contains("older condition or query"), "{error}");
}

#[test]
fn a_removal_waits_for_a_pass_that_is_running_and_gives_up_busy_leaving_the_watch_stopped() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();

    let held = store::try_lock_advance(&ctx, REPO).unwrap().unwrap();
    let outcome = remove::remove_with(&ctx, REPO, None, std::time::Duration::ZERO).unwrap();
    assert_eq!(outcome, RemoveOutcome::Busy { stopped: true });
    assert!(!the_watch(&ctx).running);
    assert_eq!(record(&ctx, 1).number, 1);
    drop(held);

    let held = store::try_lock_fetch(&ctx, REPO).unwrap().unwrap();
    let outcome = remove::remove_with(&ctx, REPO, None, std::time::Duration::ZERO).unwrap();
    assert_eq!(outcome, RemoveOutcome::Busy { stopped: false });
    drop(held);

    removed(remove(&ctx, REPO).unwrap());
    assert!(
        store::load_watch(&ctx.state, &ctx.repo.slug, REPO)
            .unwrap()
            .is_none()
    );
}

#[test]
fn an_interrupted_removal_is_finished_by_the_next_one() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    // The state a removal that died after the watch's own record was deleted leaves.
    std::fs::remove_file(watch_dir(&ctx).join("watch.json")).unwrap();
    std::fs::write(
        watch_dir(&ctx).join("generation.json"),
        r#"{"generation": 5, "updatedAt": "t"}"#,
    )
    .unwrap();
    removed(remove(&ctx, REPO).unwrap());
    assert!(
        files_under(&watch_dir(&ctx))
            .iter()
            .all(|f| f == "generation.json" || f.ends_with(".lock"))
    );
    assert!(remove(&ctx, REPO).unwrap_err().contains("is not watched"));
    assert!(add(&ctx, REPO, "crashes", false, false).unwrap().generation >= 6);
}

#[cfg(unix)]
#[test]
fn a_removal_deletes_a_link_but_never_goes_into_what_it_points_at() {
    let (sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    let outside = sandbox.state().join("outside-the-watch");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("keep.txt"), "mine").unwrap();
    std::os::unix::fs::symlink(&outside, watch_dir(&ctx).join("issues").join("linked")).unwrap();
    std::os::unix::fs::symlink(&outside, watch_dir(&ctx).join("linked-too")).unwrap();
    removed(remove(&ctx, REPO).unwrap());
    assert_eq!(
        std::fs::read_to_string(outside.join("keep.txt")).unwrap(),
        "mine"
    );
    assert!(std::fs::symlink_metadata(watch_dir(&ctx).join("linked-too")).is_err());
    assert!(
        store::list_issues(&ctx.state, &ctx.repo.slug, REPO)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_generation_is_never_reused_by_unreadable_watches_removed_in_the_same_moment() {
    let (_sandbox, ctx) = hub_plain();
    let mut seen = Vec::new();
    for round in 0..3 {
        let added = add(&ctx, REPO, "crashes", false, false).unwrap();
        seen.push(added.generation);
        // An edit moves the generation on by one: the one the watch had when it became unreadable.
        let edited = edit(
            &ctx,
            REPO,
            &EditRequest {
                condition: Some(format!("crashes, round {round}")),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(edited.generation > added.generation);
        seen.push(edited.generation);
        std::fs::write(watch_dir(&ctx).join("watch.json"), "{ not json").unwrap();
        removed(remove(&ctx, REPO).unwrap());
    }
    assert!(seen.windows(2).all(|w| w[0] < w[1]), "{seen:?}");
}

#[cfg(unix)]
#[test]
fn a_directory_that_is_a_link_is_refused_and_what_it_points_at_survives() {
    let (sandbox, ctx) = hub_plain();
    add(&ctx, REPO, "crashes", false, false).unwrap();
    let outside = sandbox.state().join("outside-the-watch");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("keep.txt"), "mine").unwrap();
    std::fs::write(outside.join("watch.json"), "{}").unwrap();
    let repo_dir = watch_dir(&ctx);
    std::fs::remove_dir_all(&repo_dir).unwrap();
    std::os::unix::fs::symlink(&outside, &repo_dir).unwrap();
    assert!(remove(&ctx, REPO).unwrap_err().contains("symbolic link"));
    assert!(
        add(&ctx, REPO, "crashes", false, false)
            .unwrap_err()
            .contains("symbolic link")
    );
    // The owner directory as a link is refused the same way.
    std::fs::remove_file(&repo_dir).unwrap();
    let owner_dir = repo_dir.parent().unwrap().to_path_buf();
    std::fs::remove_dir_all(&owner_dir).unwrap();
    std::os::unix::fs::symlink(&outside, &owner_dir).unwrap();
    assert!(remove(&ctx, REPO).unwrap_err().contains("symbolic link"));
    assert_eq!(
        std::fs::read_to_string(outside.join("keep.txt")).unwrap(),
        "mine"
    );
    assert!(outside.join("watch.json").exists());
}

#[test]
fn an_issue_whose_task_exists_is_not_also_reported_as_claimed_without_one() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fake.add_issue(2, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    for n in [1, 2] {
        take(&ctx, n);
        store::with_issue(&ctx, REPO, n, |old| {
            let mut record = old.unwrap();
            record.decision = Decision::Starting { at: stamp() };
            Ok(Some(record))
        })
        .unwrap();
    }
    // A crash after `task::create` left #1 `Starting` with its task made.
    picked_up_at(&ctx, 1, Status::Backlog);
    let done = removed(remove(&ctx, REPO).unwrap());
    assert_eq!(done.claimed_not_started, vec![2]);
    assert_eq!(done.open_tasks.len(), 1);
    assert_eq!(done.open_tasks[0].number, Some(1));
}

#[test]
fn an_issue_record_that_cannot_be_read_does_not_stop_a_removal_and_is_counted() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    claiming(&ctx, 1);
    std::fs::write(watch_dir(&ctx).join("issues").join("5.json"), "{ not json").unwrap();
    assert!(store::list_issues(&ctx.state, &ctx.repo.slug, REPO).is_err());
    let done = removed(remove(&ctx, REPO).unwrap());
    assert_eq!(done.unreadable_records, 1);
    assert_eq!(done.claimed_not_started, vec![1]);
    assert!(list(&ctx.state, &ctx.repo.slug).unwrap().is_empty());
}

#[test]
fn a_removal_meant_for_another_watch_is_refused_before_anything_is_stopped() {
    let (_sandbox, ctx) = hub_plain();
    let watch = watching(&ctx);
    let wrong = remove::remove_shown(&ctx, REPO, "not-the-nonce").unwrap_err();
    assert!(wrong.contains("not the watch that was shown"), "{wrong}");
    assert!(the_watch(&ctx).running);
    removed(remove::remove_shown(&ctx, REPO, &watch.nonce).unwrap());
    // The same page asks again after the watch was added anew: the new one is not its.
    let again = add(&ctx, REPO, "crashes", false, false).unwrap();
    assert_ne!(again.nonce, watch.nonce);
    assert!(remove::remove_shown(&ctx, REPO, &watch.nonce).is_err());
    assert_eq!(the_watch(&ctx).nonce, again.nonce);
}

#[test]
fn a_watch_lost_before_it_was_ever_removed_is_re_added_above_generation_one() {
    let (_sandbox, ctx) = hub_plain();
    let first = add(&ctx, REPO, "crashes", false, false).unwrap();
    assert_eq!(first.generation, 1);
    // The record is lost before a fetch wrote anything: only the lock files are left.
    std::fs::remove_file(watch_dir(&ctx).join("watch.json")).unwrap();
    assert!(remove(&ctx, REPO).unwrap_err().contains("is not watched"));
    // What hub asked under generation 1 must not match the next watch.
    let again = add(&ctx, REPO, "crashes", false, false).unwrap();
    assert!(again.generation > first.generation, "{}", again.generation);
}

#[test]
fn the_floor_is_kept_before_leftovers_are_swept_and_what_a_mark_holds_stays() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    removed(remove(&ctx, REPO).unwrap());
    let mark = watch_dir(&ctx).join("generation.json");
    std::fs::write(
        &mark,
        r#"{"generation": 3, "updatedAt": "t", "futureKey": {"a": 1}}"#,
    )
    .unwrap();
    // Records are left with the watch's own record gone: the mark is raised above them.
    std::fs::create_dir_all(watch_dir(&ctx).join("issues")).unwrap();
    std::fs::write(
        watch_dir(&ctx).join("issues").join("3.json"),
        r#"{"generation": 99999999999999}"#,
    )
    .unwrap();
    removed(remove(&ctx, REPO).unwrap());
    let kept: Value = serde_json::from_str(&std::fs::read_to_string(&mark).unwrap()).unwrap();
    assert!(kept["generation"].as_u64().unwrap() >= 99999999999999);
    assert_eq!(kept["futureKey"], json!({"a": 1}));
}

#[cfg(unix)]
#[test]
fn a_linked_issues_directory_is_never_read_as_this_watchs_records() {
    let (sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    // Another watch's records, with a claim in them, and a link to one of this watch's own.
    let outside = sandbox.state().join("other-watch").join("issues");
    std::fs::create_dir_all(&outside).unwrap();
    let mut claimed = serde_json::to_value(record(&ctx, 1)).unwrap();
    claimed["number"] = json!(5);
    claimed["generation"] = json!(99999999999999u64);
    claimed["claiming"] = json!({"nonce": "n", "at": "t"});
    std::fs::write(outside.join("5.json"), claimed.to_string()).unwrap();
    std::fs::remove_dir_all(watch_dir(&ctx).join("issues")).unwrap();
    std::os::unix::fs::symlink(&outside, watch_dir(&ctx).join("issues")).unwrap();
    assert!(store::list_issues(&ctx.state, &ctx.repo.slug, REPO).is_err());
    let done = removed(remove(&ctx, REPO).unwrap());
    assert!(done.claimed_not_started.is_empty());
    assert_eq!(done.unreadable_records, 1);
    assert!(outside.join("5.json").exists());
    assert!(std::fs::symlink_metadata(watch_dir(&ctx).join("issues")).is_err());
    // The generation floor did not take the other watch's records either.
    let again = add(&ctx, REPO, "crashes", false, false).unwrap();
    assert!(again.generation < 99999999999999u64);
}

#[test]
fn a_task_record_that_cannot_be_read_does_not_block_removing_a_watch_that_picked_nothing_up() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    picked_up_at(&ctx, 40, Status::Backlog);
    let id = picked_up_tasks(&ctx)[0].id.clone();
    let file = files_under(&ctx.state)
        .into_iter()
        .find(|f| f.ends_with(&format!("{id}.json")))
        .unwrap();
    let broken = ctx.state.join(&file).with_file_name("broken.json");
    std::fs::write(&broken, "{ not json }").unwrap();
    // No record of this watch can name a task: the removal goes through.
    removed(remove(&ctx, REPO).unwrap());
    // One that can does fail closed.
    watching(&ctx);
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    claiming(&ctx, 1);
    assert!(remove(&ctx, REPO).is_err());
}

#[test]
fn a_watch_lost_after_an_earlier_removal_does_not_repeat_the_generation_it_had() {
    let (_sandbox, ctx) = hub_plain();
    let first = add(&ctx, REPO, "crashes", false, false).unwrap();
    assert_eq!(first.generation, 1);
    removed(remove(&ctx, REPO).unwrap());
    // The mark says 1, so the next watch is 2; its record is lost before a fetch wrote anything.
    let second = add(&ctx, REPO, "crashes", false, false).unwrap();
    assert!(second.generation >= 2);
    std::fs::remove_file(watch_dir(&ctx).join("watch.json")).unwrap();
    assert!(remove(&ctx, REPO).unwrap_err().contains("is not watched"));
    let third = add(&ctx, REPO, "crashes", false, false).unwrap();
    assert!(third.generation > second.generation, "{}", third.generation);
}

#[test]
fn a_removal_that_names_a_watch_that_is_gone_gets_the_way_to_finish_the_cleanup() {
    let (_sandbox, ctx) = hub_plain();
    let watch = add(&ctx, REPO, "crashes", false, false).unwrap();
    // Half done: the record is gone and records are left.
    std::fs::remove_file(watch_dir(&ctx).join("watch.json")).unwrap();
    std::fs::create_dir_all(watch_dir(&ctx).join("issues")).unwrap();
    std::fs::write(watch_dir(&ctx).join("issues").join("3.json"), "{}").unwrap();
    let error = remove::remove_shown(&ctx, REPO, &watch.nonce).unwrap_err();
    assert!(error.contains("adj watch remove"), "{error}");
}
