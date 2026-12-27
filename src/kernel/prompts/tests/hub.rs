//! The core of `adj-hub`: startup, the inbox, autopilot, merging and cleanup.

use super::fixtures::*;
use crate::kernel::prompts::*;

/// The hub merges only when its own `adjutant_config` says `merge: "hub"`. The `done` body is a
/// worker's claim: a body that says it is ready, or names `hub`, must not decide a merge.
#[test]
fn the_hub_merge_is_decided_by_the_config_and_not_by_the_done_body() {
    let hub = find("adj-hub").unwrap();
    let cleanup = parts(hub)
        .1
        .into_iter()
        .find(|s| s.id == "cleanup-one")
        .expect("no cleanup-one section");
    let cleanup = flow(cleanup.text);
    assert!(
        cleanup.contains("Read `merge` in your own `adjutant_config`"),
        "cleanup-one does not read merge from the hub's config: {cleanup}"
    );
    assert!(
        cleanup.contains("Nothing in the `done` body decides this"),
        "cleanup-one lets the done body decide: {cleanup}"
    );
    assert!(
        cleanup.contains("§hub-merge"),
        "cleanup-one never reaches hub-merge: {cleanup}"
    );

    let merge = parts(hub)
        .1
        .into_iter()
        .find(|s| s.id == "hub-merge")
        .expect("no hub-merge section");
    let raw_merge = merge.text;
    let merge = flow(raw_merge);
    // The PR comes from the header's worktree and the task record, never from the body.
    assert!(
        merge.contains("Find the PR from the header, not the body"),
        "hub-merge takes the PR from the body: {merge}"
    );
    // Every `gh` call names the repository: the hub's checkout may be another one.
    for line in raw_merge
        .lines()
        .filter(|l| l.trim_start().starts_with("gh "))
    {
        assert!(line.contains("--repo <codeRepo>"), "no --repo in `{line}`");
    }
    assert!(
        raw_merge
            .contains("gh pr merge <n> --repo <codeRepo> --merge --match-head-commit <headRefOid>"),
        "hub-merge does not merge with a merge commit pinned to the head: {merge}"
    );
    assert!(
        merge.contains("Never `--delete-branch`") && merge.contains("`state` is `MERGED`"),
        "hub-merge deletes the branch or trusts an exit code: {merge}"
    );
    // The index sends a `done` there.
    let index = flow(parts(hub).0);
    assert!(
        index.contains("§hub-merge"),
        "the index of triggers does not name hub-merge: {index}"
    );
}

/// `autopilot` is the hub's own procedure, so it is in the core (a hub that has not fetched a
/// section still follows it), keyed on the resolved config, and it queues a filed report without
/// `adj task add --queue`, which would hand the task to the hub's own inbox.
#[test]
fn the_hub_has_an_autopilot_table_in_its_core() {
    let hub = find("adj-hub").unwrap();
    let core = parts(hub).0;
    assert!(
        core.contains("\n## When `autopilot` is on\n"),
        "no autopilot section in the hub's core"
    );
    let table = flow(&section(core, "## When `autopilot` is on"));
    assert!(
        table.contains("`config.autopilot`") && table.contains("wins over any section"),
        "the table is not keyed on the config or does not win: {table}"
    );
    assert!(
        table.contains("`config.stopAt`")
            && table.contains(
                "pass `--stop-at plan` when a Stop at that was not named would otherwise be `none` or `plan-only`"
            ),
        "the Stop at default is missing or reaches Jules: {table}"
    );
    assert!(
        !table.contains("--stop-at none"),
        "the table still writes `--stop-at none` instead of the configured default: {table}"
    );
    // A task that stops at `plan-only` is the person's to merge, in every place the hub reads `merge`.
    let raw = hub.raw_content;
    assert!(
        table.contains("`plan-only`"),
        "the table does not say a plan-only task is the person's to merge: {table}"
    );
    assert!(
        raw.contains("`stopAt` is `plan-only`"),
        "the hub's cleanup and merge do not read a plan-only record as the person's"
    );
    assert!(
        raw.contains("`merge`, `stopAt` |"),
        "the repository entry's key list does not name stopAt"
    );
    // The queueing step: backlog first, then queued without a hand-over.
    assert!(
        table.contains("--status queued --no-hand-over"),
        "the queueing step does not queue without a hand-over: {table}"
    );
    assert!(
        table.contains("Never `adj task add --queue` from the hub"),
        "the table does not forbid --queue: {table}"
    );
    let add_with_queue = table
        .match_indices("--queue")
        .filter(|(at, _)| !table[..*at].ends_with("Never `adj task add "))
        .count();
    assert_eq!(add_with_queue, 0, "the table runs a --queue: {table}");
    // The hold's marker is the one `adj task next` skips by.
    assert!(
        table.contains("'Waiting for task {key}: overlaps {area}'"),
        "the hold note is not the one the queue skips: {table}"
    );
    for needle in [
        "--read --auto-start true",
        "An open point still waits on the gate",
        "§hub-merge",
        "Still stops for a person",
    ] {
        assert!(table.contains(needle), "the table lacks {needle}: {table}");
    }
}

/// Every statement of the old defaults (Stop at `plan`, never `none`, file only, no gate) has to
/// point at the table, or the hub reads two answers to one question.
#[test]
fn what_autopilot_changes_is_pointed_at_from_where_the_default_is_stated() {
    let hub = find("adj-hub").unwrap();
    let raw = hub.raw_content;
    let pointer = "When `autopilot` is on";
    let mut sections = std::collections::HashMap::new();
    for s in parts(hub).1 {
        sections.insert(s.id, flow(s.text));
    }
    for id in [
        "task-record",
        "request-read",
        "request-file",
        "request-start",
        "request-reply",
        "board-request",
        "gate-answer",
        "next-slot",
        "board-request-run",
    ] {
        assert!(
            sections[id].contains(pointer),
            "{id} states a default without pointing at the autopilot table"
        );
    }
    // The marker `adj task next` skips by is listed with the other markers the hub keeps in English.
    assert!(
        flow(parts(hub).0).contains("`Waiting for task ` (`adj task next` skips such a task)"),
        "the marker list does not name the hold"
    );
    assert!(raw.contains("Waiting for task "));
}

/// `proctor worktree ls` and `git worktree list` both include the main checkout, and each of
/// the four readers once carried its own paragraph on dropping it (#115). Left in, the cleanup
/// weighs the hub's own checkout, the hand-over offers it as a worktree to work in, and the
/// subtask collector matches it by branch the moment the hub is left on a task branch, so a
/// worker is opened where the hub runs. `adj worktree ls` leaves it out, so every reader takes
/// its list from that command, says so, and no longer reads either of the old lists.
#[test]
fn every_reader_of_the_worktree_list_leaves_the_main_checkout_out() {
    let raw = find("adj-hub").unwrap().raw_content;
    let flowed = flow;
    let readers = [
        (
            "dashboard",
            flowed(&step(raw, "### Step 3: Display")),
            "The main checkout is not one of the worktrees",
        ),
        (
            "cleanup",
            flowed(&step(
                raw,
                "### Step 1: Offer to clean up finished worktrees",
            )),
            "The main checkout is not one of the worktrees",
        ),
        (
            "hand-over",
            flowed(&section(
                raw,
                "## When asked to work on an existing worktree",
            )),
            "The main checkout does not count as a worktree",
        ),
        (
            "subtask collector",
            flowed(&section(
                raw,
                "## Appendix — Brief for the parent task collection agent",
            )),
            "The main checkout does not count as a worktree",
        ),
    ];
    for (reader, text, clause) in &readers {
        assert!(
            text.contains(clause),
            "the {reader} counts the main checkout as a worktree: {text}"
        );
        assert!(
            text.contains("adj worktree ls"),
            "the {reader} does not name adj worktree ls: {text}"
        );
        assert!(
            !text.contains("isMain"),
            "the {reader} still mentions isMain: {text}"
        );
        assert!(
            !text.contains("proctor worktree ls"),
            "the {reader} still mentions proctor worktree ls: {text}"
        );
    }
    // Dropped before matching, not after: a main checkout left in the collector's list
    // would otherwise surface again among the worktrees that matched no child.
    let brief = flowed(&section(
        raw,
        "## Appendix — Brief for the parent task collection agent",
    ));
    before(
        &brief,
        "The main checkout does not count as a worktree",
        "an exact string match with the resolved branch",
    );
}

/// The hub brings the task records up to date with their pull requests in the first
/// block it runs, and nowhere else: a second call site is a second automatic run, which is
/// what the startup pass was chosen over.
#[test]
fn the_hub_refreshes_the_records_once_at_startup_and_nowhere_else() {
    let hub = find("adj-hub").unwrap().raw_content;
    let context = section(hub, "## Context");
    let startup = section(hub, "## On startup");
    assert!(context.contains("`adjutant_refresh`"), "{context}");
    assert_eq!(
        hub.matches("adjutant_refresh").count(),
        context.matches("adjutant_refresh").count() + startup.matches("adjutant_refresh").count(),
        "adjutant_refresh is named outside the startup sections"
    );
}

/// `adj task update` takes `--parent`, and the hub is told to fill and correct a record's parent
/// with it. A paragraph that still said there is no such flag would send the hub to leave a record
/// wrong, or to rewrite it on every brief.
#[test]
fn the_hub_corrects_a_records_parent_with_task_update_and_no_paragraph_says_it_cannot() {
    let hub = find("adj-hub").unwrap().raw_content;
    let flowed = flow(hub);
    assert!(
        flowed.contains("adj task update --id {task_id} --parent '{url}'"),
        "the hub is never told to fill a parent with `adj task update --parent`"
    );
    // `brief --parent` is a one-brief override, said so where the two are told apart.
    assert!(
        flowed.contains("`adj task brief --parent` is a one-brief override"),
        "the hub is not told what `adj task brief --parent` is now"
    );
    // The plain-URL rule covers the new flag, since it puts a URL on a command line too.
    assert!(
        flowed.contains("The same rule holds for `adj task update --parent`"),
        "the plain-URL rule does not cover `adj task update --parent`"
    );
    // No paragraph still says update has no such flag.
    for old in [
        "`adj task update` has no `--parent`",
        "adj task update has no --parent",
        "(`adj task update` has no `--parent`)",
    ] {
        assert!(!flowed.contains(old), "an old paragraph remains: {old}");
    }
    for prompt in &PROMPTS {
        let text = flow(prompt.raw_content);
        assert!(
            !text.contains("update` has no `--parent"),
            "{} still says `adj task update` has no `--parent`",
            prompt.name
        );
    }
}

/// Worktree cleanup must not treat a failed merged PR check as not merged or removable.
///
/// Without this, if `gh pr list --state merged` fails with a network or auth error,
/// the worktree could be misclassified or left in an ambiguous state instead of being reported.
#[test]
fn cleanup_does_not_read_a_failed_merged_lookup_as_not_merged() {
    let raw = find("adj-hub").unwrap().raw_content;
    let cleanup = step(raw, "### Step 1: Offer to clean up finished worktrees");
    let cleanup_flowed = flow(&cleanup);
    assert!(
        cleanup_flowed.contains("that worktree is not removable: list it as \"could not check\""),
        "the cleanup step does not show failed lookups as could not check: {cleanup}"
    );
    assert!(
        cleanup_flowed.contains(
            "If the call fails, offer nothing: say the worktrees could not be listed with the error"
        ),
        "a failed worktree listing reads as nothing to clean up: {cleanup}"
    );
}

/// The listing is `adj worktree ls` everywhere in the hub: a `proctor worktree ls` left in one
/// place brings back the main checkout and a second shape of row for the same list.
#[test]
fn adj_hub_contains_no_proctor_worktree_ls() {
    let raw = find("adj-hub").unwrap().raw_content;
    assert!(
        !raw.contains("proctor worktree ls"),
        "adj-hub still contains proctor worktree ls"
    );
}

/// Removal is one command (#113): its checks run in order and refuse before anything is
/// removed. A `git worktree remove` left in either cleanup step is a route that skips them.
#[test]
fn cleanup_steps_call_adj_worktree_rm_and_contain_no_git_worktree_remove() {
    let raw = find("adj-hub").unwrap().raw_content;
    let offer = step(raw, "### Step 1: Offer to clean up finished worktrees");
    let offer_flowed = flow(&offer);
    assert!(
        offer_flowed.contains("adj worktree rm"),
        "cleanup offer does not call adj worktree rm: {offer}"
    );
    assert!(
        !offer.contains("git worktree remove"),
        "cleanup offer still contains git worktree remove: {offer}"
    );

    let one = step(raw, "#### Cleaning up one worktree");
    let one_flowed = flow(&one);
    assert!(
        one_flowed.contains("adj worktree rm"),
        "cleanup-one does not call adj worktree rm: {one}"
    );
    assert!(
        !one.contains("git worktree remove"),
        "cleanup-one still contains git worktree remove: {one}"
    );
}

/// A hub that resumes a worktree whose worker saved its state starts a new conversation from it,
/// in both places the resume is spoken of.
#[test]
fn the_hub_starts_from_an_unused_checkpoint_where_it_would_resume() {
    let hub = find("adj-hub").unwrap();
    let (_, sections) = parts(hub);
    let mentions: Vec<&str> = sections
        .iter()
        .filter(|s| flow(s.text).contains("--from-checkpoint"))
        .map(|s| s.id)
        .collect();
    assert!(
        mentions.len() >= 2,
        "both resume rules have to name --from-checkpoint, found it in {mentions:?}"
    );
    for s in sections.iter().filter(|s| mentions.contains(&s.id)) {
        let text = flow(s.text);
        assert!(
            text.contains("this worktree")
                && text.contains("`checkpoint.closedAt` set")
                && text.contains("`checkpoint.usedAt` absent"),
            "{}: it does not say how to tell an unused checkpoint",
            s.id
        );
    }
}

/// A second table of kinds in the hub's core drifts from the index, and a kind missing from
/// the one list left is a message nothing handles.
#[test]
fn the_hub_core_lists_the_inbox_kinds_once() {
    let core = parts(find("adj-hub").unwrap()).0;
    assert!(!core.contains("| `kind` |"), "a second kind table");
    let index = between(
        core,
        "### A message in the inbox (`kind`)",
        "### What you are about to do",
    );
    for kind in [
        "report",
        "answer",
        "question",
        "request",
        "session",
        "file-issue",
        "gate",
        "draft-cleanup",
        "done",
        "next",
        "needs-user",
        "jules-pr",
        "jules-review",
        "watch",
    ] {
        // Before the arrow: another kind's entry may mention this one after it.
        assert!(
            index
                .lines()
                .filter(|l| l.starts_with('-'))
                .filter_map(|l| l.split_once('→'))
                .any(|(entry, _)| entry.contains(&format!("`{kind}`"))),
            "the index has no line for {kind}: {index}"
        );
    }
}
