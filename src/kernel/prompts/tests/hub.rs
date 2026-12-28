//! The core of `adj-hub`: startup, the inbox, autopilot, merging and cleanup.

use super::fixtures::*;
use crate::kernel::prompts::*;

/// Whether the hub merges is `adj pr merge-check`'s answer, which reads the config, the record and
/// the PR (`task::check_merge`, held by its tests). The PR is taken from the header's worktree and
/// the task record, not from the body (`a_body_that_names_something_else_is_a_persons`,
/// `a_pr_of_another_repository_is_a_persons`). The `done` body is a worker's claim: nothing in
/// the procedure lets it, or the hub's own reading, decide a merge.
#[test]
fn the_hub_merge_is_decided_by_the_command_and_not_by_the_done_body() {
    let hub = find("adj-hub").unwrap();
    let cleanup = parts(hub)
        .1
        .into_iter()
        .find(|s| s.id == "cleanup-one")
        .expect("no cleanup-one section");
    let cleanup = flow(cleanup.text);
    assert!(
        cleanup.contains("adj pr merge-check --message '<inbox file name>' --json"),
        "cleanup-one does not run the check: {cleanup}"
    );
    assert!(
        cleanup.contains("your own `merge` config")
            && cleanup.contains("Nothing in the `done` body decides this"),
        "cleanup-one lets the done body decide: {cleanup}"
    );
    assert!(
        cleanup.contains("§hub-merge"),
        "cleanup-one never reaches hub-merge: {cleanup}"
    );
    // A `draft-cleanup` never merges, and a command that fails is a person's.
    assert!(
        cleanup.contains("`draft-clear`: a `draft-cleanup` whose PR passed")
            && cleanup.contains("Never merge.")
            && cleanup
                .contains("a command that fails, or an outcome not listed here: merge nothing"),
        "cleanup-one does not hold back on a draft or a failure: {cleanup}"
    );

    let merge = parts(hub)
        .1
        .into_iter()
        .find(|s| s.id == "hub-merge")
        .expect("no hub-merge section");
    let raw_merge = merge.text;
    let merge = flow(raw_merge);
    // The merge goes to the repository the command read, host included.
    assert!(
        merge.contains("`<codeRepo>`, `<n>` and `<head>` are the answer's `repo`, `pr` and `head`"),
        "hub-merge takes the repository from elsewhere than the answer: {merge}"
    );
    // Every `gh` call names the repository: the hub's checkout may be another one.
    for line in raw_merge
        .lines()
        .filter(|l| l.trim_start().starts_with("gh "))
    {
        assert!(line.contains("--repo <codeRepo>"), "no --repo in `{line}`");
    }
    assert!(
        raw_merge.contains("gh pr merge <n> --repo <codeRepo> --merge --match-head-commit <head>"),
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

/// A worktree removed before its message was read answers `person`; its tasks are still settled
/// by the paragraph for that, for a `done` as for a `draft-cleanup`.
#[test]
fn an_already_removed_worktree_is_settled_whatever_the_message() {
    let hub = find("adj-hub").unwrap();
    let cleanup = parts(hub)
        .1
        .into_iter()
        .find(|s| s.id == "cleanup-one")
        .expect("no cleanup-one section");
    let cleanup = flow(cleanup.text);
    assert!(
        cleanup.contains(
            "When the reason is `unlisted-worktree` and `adj worktree ls` does not list the header's path at all"
        ) && cleanup.contains("to a `done` and a `draft-cleanup` alike")
            && cleanup.contains("it was already removed"),
        "{cleanup}"
    );
}

/// A `cleanup` removes a worktree only where somebody approved it and the rule for that approval
/// is known: a `done` that says it is ready to merge was sent without the cleanup gate, and two
/// records leave it open which rule holds.
#[test]
fn a_cleanup_outcome_removes_only_what_was_approved() {
    let hub = find("adj-hub").unwrap();
    let cleanup = parts(hub)
        .1
        .into_iter()
        .find(|s| s.id == "cleanup-one")
        .expect("no cleanup-one section");
    let cleanup = flow(cleanup.text);
    before(&cleanup, "## Ready to merge", "run this section as written");
    for needle in [
        "nobody approved removing the worktree: do not remove it, tell the person that the PR is theirs to merge and the worktree is kept, and ack",
        "With more than one, or when the listing fails, which approval rule applies cannot be told: go to 4 and remove nothing",
        "unfinished records with status `pr` or a `pr`: one is the record, and none is a task without a PR",
    ] {
        assert!(cleanup.contains(needle), "lacks {needle}: {cleanup}");
    }
}

/// Only the outcome `merge` merges, and an error or an outcome the table does not have is a
/// person's: a hub that reads a failure as "nothing in the way" merges what nothing checked.
#[test]
fn only_the_merge_outcome_merges_and_an_error_is_a_persons() {
    let hub = find("adj-hub").unwrap();
    let merge = parts(hub)
        .1
        .into_iter()
        .find(|s| s.id == "hub-merge")
        .expect("no hub-merge section");
    let raw_merge = merge.text;
    let merge = flow(raw_merge);
    assert!(
        merge.contains("**Only `merge` allows merging.**")
            && merge
                .contains("The command failing, or an outcome not in this table, is a person's."),
        "{merge}"
    );
    before(&merge, "Only `merge` allows merging", "gh pr merge");
    for outcome in ["merge", "merged", "worker", "person", "pending", "cleanup"] {
        assert!(
            merge.contains(&format!("| `{outcome}` |")),
            "no row for {outcome}: {merge}"
        );
    }
    // Where each row goes: two destinations swapped would merge what waits, or wait for ever.
    let row = |outcome: &str| {
        let start = format!("| `{outcome}` |");
        raw_merge
            .lines()
            .find_map(|l| l.trim().strip_prefix(start.as_str()))
            .unwrap_or_else(|| panic!("no row for {outcome}"))
            .trim_end_matches('|')
            .trim()
    };
    assert_eq!(row("merge"), "Step 2.");
    assert!(row("merged").contains("do not merge again. Step 4."));
    assert_eq!(row("pending"), "Step 5.");
    assert_eq!(row("cleanup"), "As §cleanup-one's `cleanup` bullet says.");
    assert!(row("worker").starts_with("`adjutant_tell`") && !row("worker").contains("Step "));
    assert!(row("person").starts_with("Do not merge,") && !row("person").contains("Step "));
    // And the steps the rows name are those.
    for step in ["2. **Merge.**", "4. `git fetch`", "5. **`pending`**"] {
        assert!(merge.contains(step), "no step `{step}`: {merge}");
    }
    // The wait decides nothing: the check is run again.
    assert!(
        merge.contains("Then run `adj pr merge-check` again and go by its answer."),
        "{merge}"
    );
    assert!(
        merge.contains("do not ack") && merge.contains("At most 30 minutes"),
        "`pending` may be acked or wait for ever: {merge}"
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
                "pass `--stop-at plan` when a Stop at that was not named would otherwise be `none`, `plan-only` or `plan-then-run`"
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
    // The record is read by `adj pr merge-check` (`a_plan_only_task_is_never_merged`).
    assert!(
        flow(raw).contains(
            "never answers `merge` for a picked-up, taken-over or `plan-only` task, and the person merges those"
        ),
        "the hub does not say who answers for a plan-only record"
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

/// Resume or saved state is `adj task start`'s choice: the procedure says what it chooses and
/// hands the hub no command of its own for either, which would reload the whole old context.
#[test]
fn the_hub_leaves_the_choice_of_a_resume_to_adj_task_start() {
    let hub = find("adj-hub").unwrap();
    let (_, sections) = parts(hub);
    let spawn = sections.iter().find(|s| s.id == "worker-spawn").unwrap();
    assert!(
        flow(spawn.text).contains(
            "A closed, unused checkpoint of this worktree: a new conversation from the saved state"
        ),
        "{}",
        spawn.text
    );
    // The one exception: a person asked for another agent, which `adj task start` takes no flag for.
    let moving = "adj work --worktree '{worktree}' --from-checkpoint --agent '{agent}'";
    assert!(flow(spawn.text).contains(moving), "{}", spawn.text);
    for s in &sections {
        let text = flow(s.text).replace(moving, "");
        assert!(
            !text.contains("work --resume") && !text.contains("--from-checkpoint"),
            "{}: it starts a worker past `adj task start`",
            s.id
        );
    }
}

/// A running worker is moved from the board, where the person sees what it would cut off.
#[test]
fn the_hub_does_not_close_a_running_worker_to_move_it() {
    let hub = find("adj-hub").unwrap();
    let (core, sections) = parts(hub);
    let spawn = flow(
        sections
            .iter()
            .find(|s| s.id == "worker-spawn")
            .unwrap()
            .text,
    );
    for needed in [
        "「別のエージェントに引き継ぐ…」",
        "do not close it on your own",
        "`--task {task_id}` when it says there is no saved session",
        "under the rule for `--agent` in §task-record",
        "the agent on the task's record",
    ] {
        assert!(spawn.contains(needed), "worker-spawn lacks {needed:?}");
    }
    assert!(flow(core).contains("/ move a worker → §worker-spawn"));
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

/// How a person's words become a Stop at. Sections are fetched one at a time, so each place that
/// reads words has to be right on its own.
#[test]
fn every_place_that_reads_a_persons_words_knows_plan_then_run() {
    let hub = find("adj-hub").unwrap();
    let (core, sections) = parts(hub);
    let section = |id: &str| {
        let found = sections.iter().find(|s| s.id == id);
        flow(found.unwrap_or_else(|| panic!("no {id} section")).text)
    };
    let table = flow(&super::fixtures::section(core, "## When `autopilot` is on"));

    let record = section("task-record");
    for needle in [
        "`none` only when they asked for no approvals at all, the plan included",
        "Words that keep the plan approval never give `none`",
        "naming the PR as the place to stop, or keeping the merge for themselves (\"I'll merge it\") → `plan-only`",
        "naming the merge or the end otherwise → `plan-then-run`",
        "naming neither → `plan-then-run` when the Stop at would otherwise be `none` or `plan-then-run` (the record's own when there is a record",
        "A plain \"show me the plan first\" and nothing more: when the Stop at would otherwise be `none` (the record's own when there is a record, else `config.stopAt`), pass `--stop-at plan-then-run`",
        "Go by that value, not by `autopilot`",
        "keep the merge for the person (\"show me the plan, I'll merge it\") → `plan-only`",
        "a Stop at read from the text wins over it and is passed",
        "A plain \"show me the plan\" with Jules is no such naming: nothing is asked",
    ] {
        assert!(
            record.contains(needle),
            "task-record does not say: {needle}"
        );
    }
    for (name, text) in [
        ("request-start", section("request-start")),
        ("board-request", section("board-request")),
    ] {
        for needle in [
            "no approvals at all",
            "`plan-then-run`",
            "PR is named as the place to stop or the person keeps the merge for themselves",
            "show me the plan",
        ] {
            assert!(text.contains(needle), "{name} does not say: {needle}");
        }
    }
    // The core is at its size limit, so the table points at §task-record for the words and keeps
    // what a hub cannot infer.
    for needle in [
        "(words as in §task-record), is passed, over the record's own",
        "a plain \"show me the plan\" is `plan-then-run` where `none` would apply",
        "a `## Read first` `yes` record's is only a default",
    ] {
        assert!(table.contains(needle), "autopilot does not say: {needle}");
    }
    assert!(
        section("board-request").contains("a Stop at read from the text wins over it"),
        "a Read-first record's line still beats the text"
    );
    assert!(section("jules-plan").contains("`plan-only` or `plan-then-run`"));
    assert!(
        section("gate-answer").contains("`plan-only` or `plan-then-run` only when the comment")
    );
    // A go-ahead that asks for the plan has to change the record before the task starts, in the tab too.
    let raw = flow(hub.raw_content);
    assert_eq!(
        raw.matches("a Stop at the answer asks for, read as")
            .count(),
        2
    );
    assert!(section("gate-answer").contains("So does a Stop at the comment asks for"));
    assert!(flow(hub.raw_content).contains("a `plan-then-run` plan"));
}
