//! The `adj-report` procedure, with both ends that send and read a report.

use super::fixtures::*;
use crate::kernel::prompts::*;

/// A report carries two tasks: the one it was found in, and that one's parent.
///
/// The report used to carry only the task the reporter was holding, and the hub decides
/// placement — independent issue or sub-issue — against what the report names. A worker
/// holding one subtask of a split-up piece of work therefore handed the hub that subtask,
/// and a sibling bug got hung underneath it instead of beside it, where the real parent
/// could never see it.
#[test]
fn a_report_carries_the_task_it_was_found_in_and_that_task_s_parent() {
    let report = find("adj-report").unwrap().raw_content;
    let compose = between(report, "### 2. ", "### 3. ");
    // Matched against the step with its whitespace squeezed, for the reason the
    // base-branch guard above gives: the procedures are hard-wrapped, so re-wrapping a
    // paragraph must not decide whether this holds.
    let flowed: String = flow(&compose);
    assert!(
        compose.contains("## Found in"),
        "the report body has no slot for the task the bug was found in: {compose}"
    );
    assert!(
        compose.contains("## Parent task"),
        "the report body has no slot for that task's parent: {compose}"
    );
    // Which line fills which slot. The two headings alone are satisfied by a template
    // that never says where either value comes from, and the reporter then guesses —
    // which is the original defect with one more heading on it.
    assert!(
        flowed.contains("Found in comes from the \"Task\" line of `.claude/task-brief.md`"),
        "the report does not say Found in is the reporter's own task: {compose}"
    );
    // The reason Found in is not re-pointed at the parent. Losing it is how the slot
    // gets "fixed" back into the single field it was split out of.
    assert!(
        flowed.contains("**It is not the brief's \"Parent task\" line**"),
        "the report no longer says why Found in stays on the reporter's own task: {compose}"
    );
    assert!(
        flowed.contains("Parent task is the brief's \"Parent task\" line, copied as it stands"),
        "the report does not forward the brief's parent-task line: {compose}"
    );
    // A missing parent has to have a spelling, or the hub cannot tell "no parent" from
    // "the reporter forgot" and questions every report that is not a subtask.
    assert!(
        flowed.contains("If there is none, `-`"),
        "the report does not say what to write when there is no parent: {compose}"
    );

    // The brief's side of the labels is held by the label tests in `transport::cli::task`; this
    // side is the report heading the hub reads.
    let hub = find("adj-hub").unwrap().raw_content;
    // A report whose parent is `-` is complete, not short of a field. Without this the
    // hub asks back on every report that is not a subtask — and the reporter is told to
    // answer nothing but `[question]`, so that round trip lands in the middle of its task.
    let intake: String = flow(&step(hub, "### Step 1 — Read"));
    assert!(
        intake.contains("being `-` is not a gap"),
        "the hub reads a report with no parent as one that is missing a field"
    );
    // `-` being fine is not the heading being optional. The list of fields the hub
    // insists on is what makes a report without the heading incomplete; drop Parent task
    // from it and a report that never mentions a parent passes intake as complete.
    assert!(
        intake.contains("/ Found in (the task the requester is holding now) / Parent task."),
        "the hub no longer requires the parent heading a complete report carries"
    );
    // And the missing heading has to be spelled out as a gap, because the only other
    // reading available downstream is `-`: placement then falls to Found in and the
    // sibling bug sinks under one subtask again, which is the defect this PR fixes.
    assert!(
        intake.contains("The heading missing altogether is a gap"),
        "the hub has no rule for a report whose parent heading is missing entirely"
    );
    assert!(
        intake.contains("**Do not treat it the same as `-`**"),
        "the hub may read a missing parent heading as `-`, which re-files the bug wrong"
    );
    // Two tasks to look up, so two trackers to resolve. Reusing Found in's repository
    // for the parent is the mistake the worker's plan step is already guarded against
    // ("from the parent task's URL" above): boards carry issues from several repositories,
    // and the wrong one answers with whatever task happens to hold that number.
    assert!(
        intake.contains("Work out the tracker and repo from each one's own URL"),
        "the hub checks both tasks against a single tracker"
    );
    // The reason travels with the rule. Without it the two lookups get folded back into
    // one repository the next time this paragraph is tightened, and nothing goes red:
    // the lookup succeeds, it just answers about a different task.
    assert!(
        intake.contains("without any error"),
        "the hub does not say why the wrong tracker is dangerous"
    );
    // The lookups above are named after a URL, and Found in does not always have one:
    // a report from a worktree with no brief carries a key off the branch, and a worker
    // started on a request with no issue carries the request itself where the URL goes.
    // Without this the hub asks back for something the reporter cannot produce, or
    // assembles a URL out of a number and sends the next worker somewhere that is not
    // there.
    assert!(
        intake.contains("Found in may have no URL"),
        "the hub takes every report as naming its Found in by URL"
    );

    let placement: String = flow(&step(hub, "### Step 3 — File"));
    assert!(
        placement.contains("the report's \"Parent task\""),
        "the hub does not read the parent the report now carries"
    );
    // Naming the field is not using it. The whole point is which task the sub-issue
    // decision is taken against, so the instruction has to say that much.
    assert!(
        placement.contains("a sub-issue is decided against the report's \"Parent task\""),
        "the hub names the report's parent without placing the issue against it"
    );
    // And a report with no parent still has to be placeable, the way it was before.
    assert!(
        placement.contains(
            "Only when the report's Parent task is `-`, make the same decision against Found in"
        ),
        "the hub has no rule for a report whose parent is `-`"
    );

    // The parent then keeps travelling: the brief of the issue the hub just filed
    // carries it too, or the next worker re-derives from one subtask the design its
    // siblings already settled — the same loss, one hop further down.
    let dispatch: String = flow(&step(hub, "### Step 4 — Start it"));
    assert!(
        dispatch.contains("`--parent` is the report's \"Parent task\" as it is"),
        "the new brief does not carry the parent the report reported"
    );
    assert!(
        dispatch.contains("if that is `-`, the Found in task's"),
        "the new brief has nothing to fall back to when the report carries no parent"
    );

    // The worker's own summary of what it hands over names the same fields the hub
    // asks for, and there are four of them now. "Parent task" has a second meaning — the
    // brief's parent line — so a summary still calling the reporter's own task the parent
    // task sends the worker to the wrong line of its brief; and one that drops the
    // parent instead spends a `[question]` round trip in the middle of the worker's task,
    // which is the cost the parent heading was made required to avoid.
    let handover: String = flow(&section(find("adj-worker").unwrap().raw_content, "## 7. "));
    assert!(
        handover.contains("hand over the symptom, `file:line`, Found in and Parent task"),
        "the worker summarises the hub's required fields as some other set: {handover}"
    );
}

/// A worker that thinks its task should be split hands that to the hub through `adj-report`, and
/// files and splits nothing itself; the hub has a way to take it and a person approves first.
#[test]
fn a_worker_asks_for_a_split_through_the_report_and_never_files() {
    let worker = section(find("adj-worker").unwrap().raw_content, "## 7. ");
    let flowed = flow(&worker);
    assert!(
        flowed.contains("`adj-report` using `## Kind split`"),
        "the worker is not told to ask for a split through the report: {worker}"
    );
    assert!(
        flowed.contains("do not split it and do not file or start anything yourself"),
        "{worker}"
    );
    assert!(
        flowed.contains("do not re-parent a task either (no `adj task update --parent`"),
        "the worker is not told to leave re-parenting to the hub: {worker}"
    );
    assert!(
        flowed.contains("go on with the task as planned"),
        "{worker}"
    );
    let report = flow(find("adj-report").unwrap().raw_content);
    assert!(
        report.contains("`## Kind split` line") && report.contains("a report without it is a bug"),
        "adj-report does not describe the split kind and its default"
    );
    let hub = find("adj-hub").unwrap().raw_content;
    let handling = flow(&step(hub, "### When a worker asks to split its task"));
    assert!(
        handling.contains("The person approves before anything is filed"),
        "the hub files a worker's proposal without asking: {handling}"
    );
    // A report of this kind does not go through the bug-filing steps.
    assert!(
        flow(hub).contains("A report whose `## Kind` is `split` is not a bug report"),
        "the hub reads a split proposal as a bug"
    );
}

/// With `none` / `plan-only` / `plan-then-run` there may be nobody to answer, so a report that asks first stops
/// a task that was told to run unattended.
#[test]
fn a_bug_report_is_not_asked_about_when_the_task_runs_unattended() {
    let report = find("adj-report").unwrap().raw_content;
    assert!(
        flow(report).contains("from its \"Task\" line down to its \"Stop at\" line"),
        "the report does not read the brief as far as Stop at"
    );
    let ask = flow(&between(report, "### 3. ", "### 4. "));
    before(
        &ask,
        "When the brief's Stop at is `none`, `plan-only` or `plan-then-run`, skip this step",
        "`AskUserQuestion`",
    );
    assert!(ask.contains("leave `## Scope` out"), "{ask}");

    let core = parts(find("adj-worker").unwrap()).0;
    let row = core
        .lines()
        .find(|l| l.starts_with("| A bug outside the task (`adj-report`)"))
        .expect("the Stop at table has no row for a bug report");
    assert!(
        row.contains("unasked")
            && row.contains("`## Scope` left out")
            && row.contains("| Same as `none`. |"),
        "{row}"
    );
}
