//! Adopting a task that already exists for an issue.

use super::fake::*;
use super::fixtures::*;
use crate::registry::Context;
use crate::task::{self, Status};
use crate::watch::advance::Move;
use crate::watch::*;

#[test]
fn a_task_an_earlier_run_made_is_adopted_and_no_second_one_is_made() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    // The run stopped between `task::create` and saving `started`.
    store::with_issue(&ctx, REPO, 1, |old| {
        let mut r = old.unwrap();
        r.decision = Decision::Starting { at: stamp() };
        Ok(Some(r))
    })
    .unwrap();
    picked_up_at(&ctx, 1, Status::Queued);
    let existing = picked_up_tasks(&ctx)[0].id.clone();
    let [
        (
            1,
            Move::Started {
                task_id,
                adopted: true,
                ..
            },
        ),
    ] = &moves(advance_it(&ctx, &fake))[..]
    else {
        panic!()
    };
    assert_eq!(task_id, &existing);
    assert_eq!(picked_up_tasks(&ctx).len(), 1);
    assert!(
        matches!(record(&ctx, 1).decision, Decision::Started { ref task_id, .. } if task_id == &existing)
    );
    assert_eq!(fake.count("comment"), 0);
    // It was saved without being handed over, so the adoption hands it over, once.
    assert_eq!(requests_for(&ctx, &existing), 1);
}

/// How many requests for the task are in the hub's inbox or its archive, counting one an ack
/// is holding. A request is for the task its body's first line names.
fn requests_for(ctx: &Context, task_id: &str) -> usize {
    let inbox = ctx.state.join("inbox").join(&ctx.repo.slug);
    [inbox.clone(), inbox.join("read")]
        .iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flat_map(|read| read.flatten())
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            e.path().is_file() && (!name.starts_with('.') || name.starts_with(".acking-"))
        })
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .filter(|text| {
            text.split_once("\n---\n\n")
                .and_then(|(_, body)| body.lines().next())
                .and_then(|l| l.strip_prefix("## task "))
                .is_some_and(|id| id.trim() == task_id)
        })
        .count()
}

/// A run that stopped after `task::create` saved the task: a queued task for issue 1, the
/// issue marked starting, and nothing in the hub's inbox.
fn stopped_after_saving(ctx: &Context, fake: &Fake) -> String {
    watching(ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(ctx, fake).unwrap();
    take(ctx, 1);
    store::with_issue(ctx, REPO, 1, |old| {
        let mut r = old.unwrap();
        r.decision = Decision::Starting { at: stamp() };
        Ok(Some(r))
    })
    .unwrap();
    picked_up_at(ctx, 1, Status::Queued);
    picked_up_tasks(ctx)[0].id.clone()
}

/// A request for `task_id` as the hub's inbox holds one, put straight into `dir`.
fn put_request(dir: &std::path::Path, task_id: &str) {
    put_message(
        dir,
        "20260101T000000Z-request.md",
        &format!("## task          {task_id}\n"),
    );
}

/// A request with `body` written the way `adj send` writes one, under `file_name` in `dir`.
fn put_message(dir: &std::path::Path, file_name: &str, body: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        dir.join(file_name),
        format!("---\nfrom: dashboard\nkind: request\nsubject: x\nat: t\n---\n\n{body}"),
    )
    .unwrap();
}

#[test]
fn adopting_a_queued_task_whose_request_is_in_the_inbox_sends_no_second_one() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    let existing = stopped_after_saving(&ctx, &fake);
    put_request(&ctx.state.join("inbox").join(&ctx.repo.slug), &existing);
    let [(1, Move::Started { adopted: true, .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(requests_for(&ctx, &existing), 1);
}

#[test]
fn adopting_a_queued_task_whose_request_the_hub_already_acked_sends_no_second_one() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    let existing = stopped_after_saving(&ctx, &fake);
    put_request(
        &ctx.state.join("inbox").join(&ctx.repo.slug).join("read"),
        &existing,
    );
    let [(1, Move::Started { adopted: true, .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(requests_for(&ctx, &existing), 1);
}

#[test]
fn a_request_an_interrupted_ack_is_holding_still_counts_as_handed_over() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    let existing = stopped_after_saving(&ctx, &fake);
    // The hub took the message and stopped before filing it: it exists under the holding name.
    put_message(
        &ctx.state.join("inbox").join(&ctx.repo.slug),
        ".acking-1-0-20260101T000000Z-request.md",
        &format!("## task          {existing}\n"),
    );
    let [(1, Move::Started { adopted: true, .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(requests_for(&ctx, &existing), 1);
    assert_eq!(
        std::fs::read_dir(ctx.state.join("inbox").join(&ctx.repo.slug))
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn a_request_for_another_task_that_quotes_this_ones_line_does_not_count() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    let existing = stopped_after_saving(&ctx, &fake);
    put_message(
        &ctx.state.join("inbox").join(&ctx.repo.slug),
        "20260101T000000Z-request.md",
        &format!("## task          other-task\n\nsee also\n## task          {existing}\n"),
    );
    let task = picked_up_tasks(&ctx).remove(0);
    assert!(!task::handed_over(&ctx, &task).unwrap());
    let [(1, Move::Started { adopted: true, .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(requests_for(&ctx, &existing), 1);
}

#[test]
fn an_inbox_that_cannot_be_read_is_an_error_not_an_absent_request() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    stopped_after_saving(&ctx, &fake);
    // A file where the inbox directory should be: reading it as a directory fails with
    // something other than "not found".
    let inbox = ctx.state.join("inbox").join(&ctx.repo.slug);
    std::fs::create_dir_all(inbox.parent().unwrap()).unwrap();
    std::fs::write(&inbox, "in the way").unwrap();
    let task = picked_up_tasks(&ctx).remove(0);
    assert!(task::handed_over(&ctx, &task).is_err());
}

/// Gives a directory its permissions back when dropped, so a failed assertion does not leave
/// the sandbox impossible to clean up.
struct Restore(std::path::PathBuf);

impl Drop for Restore {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
    }
}

#[test]
fn an_adoption_whose_lookup_works_but_whose_send_fails_is_retried_by_the_next_advance() {
    use std::os::unix::fs::PermissionsExt;
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    let existing = stopped_after_saving(&ctx, &fake);
    // Readable, so the lookup finds nothing, and not writable, so the send fails.
    let inbox = ctx.state.join("inbox").join(&ctx.repo.slug);
    std::fs::create_dir_all(&inbox).unwrap();
    let _restore = Restore(inbox.clone());
    std::fs::set_permissions(&inbox, std::fs::Permissions::from_mode(0o555)).unwrap();
    // A harness that runs as root writes there anyway: there is nothing to test then.
    let probe = inbox.join("probe");
    if std::fs::write(&probe, "").is_ok() {
        let _ = std::fs::remove_file(&probe);
        return;
    }
    let [(1, Move::Failed { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert!(!matches!(
        record(&ctx, 1).decision,
        Decision::Started { .. }
    ));
    assert_eq!(requests_for(&ctx, &existing), 0);

    std::fs::set_permissions(&inbox, std::fs::Permissions::from_mode(0o755)).unwrap();
    let [(1, Move::Started { adopted: true, .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(requests_for(&ctx, &existing), 1);
    assert!(matches!(record(&ctx, 1).decision, Decision::Started { .. }));
}

#[test]
fn a_request_for_another_task_that_shares_a_prefix_does_not_count_as_handed_over() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    let existing = stopped_after_saving(&ctx, &fake);
    put_request(
        &ctx.state.join("inbox").join(&ctx.repo.slug),
        &format!("{existing}-2"),
    );
    let task = picked_up_tasks(&ctx).remove(0);
    assert!(!task::handed_over(&ctx, &task).unwrap());
    // The separator is part of the line: an id with no space before it is not this task's.
    put_message(
        &ctx.state.join("inbox").join(&ctx.repo.slug),
        "20260101T000001Z-request.md",
        &format!("## task{existing}\n"),
    );
    assert!(!task::handed_over(&ctx, &task).unwrap());
    let [(1, Move::Started { adopted: true, .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(requests_for(&ctx, &existing), 1);
    assert!(task::handed_over(&ctx, &task).unwrap());
}

#[test]
fn an_adoption_that_cannot_hand_the_task_over_fails_and_is_retried_by_the_next_advance() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    let existing = stopped_after_saving(&ctx, &fake);
    // A file where the inbox directory should be: nothing can be written into it.
    let inbox = ctx.state.join("inbox").join(&ctx.repo.slug);
    std::fs::create_dir_all(inbox.parent().unwrap()).unwrap();
    std::fs::write(&inbox, "in the way").unwrap();
    let [(1, Move::Failed { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert!(!matches!(
        record(&ctx, 1).decision,
        Decision::Started { .. }
    ));

    std::fs::remove_file(&inbox).unwrap();
    let [
        (
            1,
            Move::Started {
                task_id,
                adopted: true,
                ..
            },
        ),
    ] = &moves(advance_it(&ctx, &fake))[..]
    else {
        panic!()
    };
    assert_eq!(task_id, &existing);
    assert_eq!(requests_for(&ctx, &existing), 1);
    assert!(matches!(record(&ctx, 1).decision, Decision::Started { .. }));
}

#[test]
fn adopting_a_task_the_hub_has_already_moved_on_sends_no_request() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    store::with_issue(&ctx, REPO, 1, |old| {
        let mut r = old.unwrap();
        r.decision = Decision::Starting { at: stamp() };
        Ok(Some(r))
    })
    .unwrap();
    picked_up_at(&ctx, 1, Status::Dispatched);
    let existing = picked_up_tasks(&ctx)[0].id.clone();
    let [(1, Move::Started { adopted: true, .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(requests_for(&ctx, &existing), 0);
}
