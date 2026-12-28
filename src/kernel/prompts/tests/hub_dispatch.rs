//! Dispatching from the hub: picking, claiming, the worktree, the brief and starting a worker.

use super::fixtures::*;
use crate::kernel::prompts::*;

/// A dispatch can be told what to branch from, and saying so must not touch the config.
///
/// `baseBranch` is a repository-level key, so answering "branch it off `feature/x`" by
/// rewriting it sends every later task in that repository to the feature branch too —
/// silently, because the next dispatch reads the same key and cannot tell it was set for
/// one task.
#[test]
fn the_worktree_step_takes_a_base_meant_for_one_dispatch() {
    let create = step(find("adj-hub").unwrap().raw_content, "### 3. ");
    let flowed = flow(&create);
    // Which of the two wins. Without this the step can describe a per-dispatch base and
    // still leave the reader to guess whether the config overrides it.
    assert_once_in(
        &create,
        "A branching point given for this dispatch takes precedence over the config's `baseBranch`",
        "the worktree step does not say the per-dispatch base wins",
    );
    assert_once_in(
        &create,
        "rewriting the config's `baseBranch` is wrong",
        "the worktree step does not say to leave the repository-wide default alone",
    );
    assert!(
        flowed.contains("adj worktree add"),
        "the worktree step does not name adj worktree add: {create}"
    );
    assert!(
        flowed.contains("--base"),
        "the worktree step does not pass --base: {create}"
    );
    assert_once_in(
        &create,
        "do not fall back to the default; ask the user",
        "the worktree step falls back to the default base in silence",
    );
    // Only the base moves. A per-dispatch base that also renamed the branch would break
    // the lookup "When asked to work on an existing worktree" does by key.
    assert_once_in(
        &create,
        "Only the branching point changes",
        "the worktree step does not say the branch and worktree names stay put",
    );
}

/// The record the hub creates carries the implementer of the route it takes.
///
/// `adj task add` defaults `--executor` to `worker`. Left off the command, every task the
/// hub records itself and hands to Jules shows on the board as the worker's: the card waits
/// on a worker that is never started, and `adj jules start` refuses the task.
#[test]
fn the_task_record_the_hub_creates_carries_the_implementer() {
    let hub = find("adj-hub").unwrap().raw_content;
    // The brief is written by `adj task brief` now, so there is no template left in the
    // procedure for an implementer line to sit in.
    assert!(
        !hub.contains("## Appendix — The worker's brief"),
        "the hub still carries a brief template"
    );
    let start = step(hub, "### 4. ");
    // The flag has to be inside the command, not in the prose that explains it — the
    // same reason the `gh pr create` guard reads the command's own span.
    let at = start
        .find("adj task add")
        .expect("the start step no longer creates the task record");
    let tail = &start[at..];
    let command = &tail[..tail.find('\n').unwrap_or(tail.len())];
    assert!(
        command.contains("--executor {implementer}"),
        "the start step records the task without its implementer: {command}"
    );
    let flowed: String = flow(&start);
    assert!(
        flowed.contains("`--executor` is the implementer (`worker` / `jules`)"),
        "the start step does not say where `--executor` comes from: {start}"
    );
    assert!(
        flowed.contains("The record and the route taken must match"),
        "the start step does not say the record and the route must agree: {start}"
    );
    let jules = flow(&step(hub, "### 5. "));
    assert!(
        jules.contains("the record is created with `--executor jules`"),
        "the Jules route records the task as the worker's: {jules}"
    );
    assert!(
        jules.contains("adj jules prepare"),
        "the Jules route does not mention adj jules prepare: {jules}"
    );
}

/// The collection agent resolved each subtask's expected branch from `worktreeName`, which
/// defaults to `{issuekey-lowercase}-{issue}`. But on a machine with proctor installed,
/// worktree creation passes `{issueKey}-{issue}` (the key spelled as it is) as proctor's
/// `{name}`, creating a branch like `{user}/ABC-819`. Because `gh pr list --head` and the
/// worktree match are exact string matches, resolving from `worktreeName` (`{user}/abc-819`)
/// found neither the PR nor the worktree, leaving an active child reported as not started.
///
/// The rule for what name a task's branch is made from lives in one place (§proctor) so that
/// worktree creation, parent-fetch branch resolution, and the collection agent's brief all
/// resolve the branch from the same name instead of drifting apart.
#[test]
fn a_subtask_s_branch_is_resolved_from_the_same_name_as_its_worktree() {
    let raw = find("adj-hub").unwrap().raw_content;

    let proctor = step(raw, "### Where proctor ends");
    let proctor_flowed: String = flow(&proctor);
    assert!(
        proctor_flowed.contains("The name a task's branch is made from"),
        "proctor section does not define the rule for what name a task's branch is made from: {proctor}"
    );
    assert!(
        proctor_flowed
            .contains("With proctor installed (`proctor` is on `PATH`): `{issueKey}-{issue}`"),
        "proctor section does not name the spelled key for proctor: {proctor}"
    );
    assert!(
        proctor_flowed.contains("Without proctor: the source's `worktreeName`"),
        "proctor section does not name worktreeName for machines without proctor: {proctor}"
    );
    assert!(
        proctor_flowed.contains("pass the expanded name, not the template"),
        "proctor section lets the worktreeName template be passed unexpanded: {proctor}"
    );
    assert!(
        proctor_flowed.contains(
            "A task without an issue has no key: the slug settled for it is the name, with or without proctor"
        ),
        "proctor section does not say what name a task without an issue uses: {proctor}"
    );
    assert!(
        proctor_flowed.contains("adj worktree-path --name '{branch name}'"),
        "proctor section does not give the command to resolve the branch from that name: {proctor}"
    );

    let fetch = step(raw, "### Fetching what sits under the parent");
    let fetch_flowed: String = flow(&fetch);
    assert!(
        fetch_flowed.contains("adj worktree-path --name '{branch name}'"),
        "fetching under parent does not use '{{branch name}}' to resolve a child's branch: {fetch}"
    );
    assert!(
        fetch_flowed.contains("The name a task's branch is made from"),
        "fetching under parent does not point to the rule in §proctor: {fetch}"
    );
    assert!(
        !fetch_flowed.contains("--name '{worktreeName}'"),
        "fetching under parent still resolves the branch from '{{worktreeName}}': {fetch}"
    );

    let create = step(raw, "### 3. Create the worktree");
    let create_flowed: String = flow(&create);
    assert!(
        create_flowed.contains("The name a task's branch is made from"),
        "worktree creation does not point to the rule in §proctor: {create}"
    );

    let brief = section(
        raw,
        "## Appendix — Brief for the parent task collection agent",
    );
    let brief_flowed: String = flow(&brief);
    assert!(
        brief_flowed.contains("--section proctor"),
        "brief-parent appendix does not tell the agent to fetch §proctor: {brief}"
    );
    assert!(
        brief_flowed.contains("The name a task's branch is made from"),
        "brief-parent appendix does not name the rule in §proctor: {brief}"
    );
}

/// A Linear task's branch is its `gitBranchName` in "3. Create the worktree" too.
///
/// "Task sources" `linear` already said to use `gitBranchName` verbatim and not build one from
/// `branchPattern`, but "3. Create the worktree" lumped Linear in with Jira and claimed no
/// conversion was needed (`ABC-819` → `{user}/ABC-819`). A hub picking a Linear task from its
/// own list would then build `{user}/ABC-819` while the tracker's branch is `gitBranchName`, so
/// a PR lookup by branch would answer "none" and a second worktree could be cut beside the
/// first. Only the worktree location follows the convention; the branch is `gitBranchName`.
#[test]
fn a_linear_task_s_branch_is_its_git_branch_name_when_the_worktree_is_created() {
    let raw = find("adj-hub").unwrap().raw_content;
    let create = step(raw, "### 3. Create the worktree");
    let flowed: String = flow(&create);
    assert!(
        flowed.contains("For `linear` the branch is the issue's `gitBranchName`"),
        "the worktree step does not take a Linear branch from gitBranchName: {create}"
    );
    assert!(
        flowed.contains("Only the worktree's location comes from the conventions"),
        "the worktree step does not keep the convention for location: {create}"
    );
    assert!(
        !flowed.contains("For `jira` / `linear`"),
        "the worktree step still lumps Linear in with Jira: {create}"
    );
}

/// The row the collector returns is handed on whole, because every column has a reader.
///
/// The handoff named two of the eleven columns — repository and item id — and a route
/// that carries only what it names drops the rest. Three of the dropped ones are read
/// further down: the record's title and `--issue-url`, which this route cannot
/// get from "1. Pick the task" because it deliberately skips that fetch; and the resolved
/// branch, without which "3. Create the worktree" rebuilds one from `branchPattern` — a
/// shape Linear's branches do not come in. The worktree path is the fourth: a child
/// that already has one is offered for `adj worktree add`, which fails on an
/// existing branch, and on a machine without proctor nothing checks first.
#[test]
fn a_row_handed_to_the_claim_step_travels_whole_rather_than_column_by_column() {
    let raw = find("adj-hub").unwrap().raw_content;
    let startup = step(raw, "### Read at startup");
    let flowed: String = flow(&startup);
    assert!(
        flowed.contains("Carry the machine row whole"),
        "the handoff still carries a hand-picked subset of the row: {startup}"
    );
    // The record's title and issue URL, named here because this is the only route that has
    // to fill them from the row; the brief's Task line is written from the record.
    assert!(
        flowed.contains("the task record's title and `--issue-url`"),
        "the title and URL the brief requires are not carried: {startup}"
    );
    // The branch. Re-deriving it is the specific failure, so the ban has to be on the
    // re-derivation and not merely on forgetting the column.
    assert!(
        flowed.contains("**it is not fetched again in §worktree**"),
        "the worktree step is left to rebuild the branch from the pattern: {startup}"
    );
    // Only the branch, though: the path still comes from the convention, or a Linear
    // child — whose branch never goes through `worktree-path` — has nowhere to live.
    assert!(
        flowed.contains("The path for its location may come from the conventions"),
        "banning the rebuild leaves the worktree with no path at all: {startup}"
    );
    // The worktree path, and the PR that says a branch exists even when no worktree does.
    assert!(
        flowed.contains("Do not create a worktree for a row that has already started"),
        "a child that is already under way is sent to create a worktree: {startup}"
    );
    assert!(
        flowed.contains("do not run `adj worktree add`"),
        "nothing says which command must not run on an existing branch: {startup}"
    );
    assert!(
        flowed.contains("For a row whose `prState` is `OPEN` but which has no worktree"),
        "a branch that exists only on the remote is branched over: {startup}"
    );

    // The readers have to still be asking for what is now carried, on both ends.
    let start = step(raw, "### 4. ");
    assert!(
        start.contains("--issue-url '{issue url}'"),
        "the record no longer takes the URL this route carries: {start}"
    );
    let brief = section(
        raw,
        "## Appendix — Brief for the parent task collection agent",
    );
    let brief_flowed: String = flow(&brief);
    assert!(
        brief_flowed.contains("\"title\": \"{title}\", \"url\": \"{URL}\""),
        "the collector's row has no title and URL columns to carry: {brief}"
    );
    assert!(
        brief_flowed.contains("{worktree path or -}"),
        "the collector's row has no worktree column to carry: {brief}"
    );
}

/// The hub writes the brief with `adj task brief`, not from a template of its own.
///
/// A template left in the procedure is a second writer for the same file: the hub fills it
/// by hand and the labels drift from the ones the command writes and the worker reads.
#[test]
fn the_hub_writes_the_brief_with_adj_task_brief() {
    let raw = find("adj-hub").unwrap().raw_content;
    assert!(!raw.contains("## Appendix — The worker's brief"));
    assert!(!raw.contains("## Appendix — The session's brief"));
    // Not even a reference to them: a pointer at a deleted section is a dead end.
    assert!(!raw.contains("Appendix — The worker's brief"));
    assert!(!raw.contains("Appendix — The session's brief"));
    assert!(!raw.contains("{task_record}"));
    let start: String = flow(&step(raw, "### 4. "));
    assert!(
        start.contains("adj task brief --id {task_id} --worktree '{worktree}' --base '{base}'"),
        "the start step does not write the brief with the command: {start}"
    );
    // The parent goes to both: the record carries it, and a re-brief passes it again.
    for command in ["adj task add --body -", "adj task brief --id"] {
        let raw_step = step(raw, "### 4. ");
        let at = raw_step
            .find(command)
            .expect("the start step lacks the command");
        let tail = &raw_step[at..];
        let line = &tail[..tail.find('\n').unwrap_or(tail.len())];
        assert!(
            line.contains("--parent '{parent task url}'"),
            "`{command}` does not take the parent task: {line}"
        );
    }
    let session: String = flow(&step(raw, "### A session request from the dashboard"));
    assert!(
        session.contains("adj task brief --worktree '{path}' --base '{base}' --instruction -"),
        "the session request does not write its brief with the command: {session}"
    );
    let switching: String = flow(&step(raw, "#### Switching to a worker"));
    assert!(
        switching.contains("--instruction -"),
        "switching to a worker does not put the note on the record: {switching}"
    );
}

/// The hub parks a task with `adj task park`, only when asked, and puts free text on stdin.
#[test]
fn the_hub_parks_a_task_with_adj_task_park_only_when_asked() {
    let raw = find("adj-hub").unwrap().raw_content;
    let parking: String = flow(&step(raw, "### Parking a task on request"));
    for piece in [
        "adj task park --id {task_id} --reason",
        "adj task unpark --id {task_id}",
        "--text -",
        "Park only when asked",
    ] {
        assert!(
            parking.contains(piece),
            "the parking note lacks {piece}: {parking}"
        );
    }
    // The ids are `task::PARK_REASONS`, which `kernel` cannot name.
    for reason in ["pdm", "design", "review", "merge-timing", "other"] {
        assert!(parking.contains(reason), "the parking note lacks {reason}");
    }
}

/// A board holds issues from several repositories, and an issue number is only unique
/// within one. The lookup for a freshly filed issue's board item filtered the board's item
/// list on the number alone, so on a multi-repo board it matched every repository's `#n`:
/// the status moved on an issue nobody had touched, or two ids reached `item-edit` and it
/// failed. The lookup has to be addressed by repo and number, and a result that is not
/// exactly one id has to stop the status update rather than pass through.
#[test]
fn a_filed_issue_s_board_item_is_found_by_its_repository_and_number() {
    let raw = find("adj-hub").unwrap().raw_content;
    let claim = step(raw, "### 2. Claim it");
    let flowed: String = flow(&claim);
    // Anywhere in the file, not only this step: the same filter pasted into another route
    // would reintroduce the bug where this guard is not looking.
    assert!(
        !raw.contains(".content.number =="),
        "a board item is still found by issue number alone"
    );
    assert!(
        flowed.contains("repository(owner: \"<owner>\", name: \"<name>\")")
            && flowed.contains("issue(number: <n>)"),
        "the lookup is not addressed by the repo the issue was filed into: {claim}"
    );
    assert!(
        flowed.contains("select(.project.id == \"<projectFields.projectId>\")"),
        "the lookup does not pick the item on this board: {claim}"
    );
    // Zero was already handled; several went through as one `--id`.
    assert!(
        flowed.contains("**Use the id only when exactly one comes back.**"),
        "the step does not say what to do when the lookup is not exactly one id: {claim}"
    );
    assert!(
        flowed.contains("more than one"),
        "several matches are not treated like none: {claim}"
    );

    // The filing route points at the lookup; naming the old command there sends the reader
    // back to the number-only filter.
    let start = step(raw, "### Step 4 — Start it");
    assert!(
        !start.contains("gh project item-list"),
        "the filing route still points at the number-only lookup: {start}"
    );
}

/// Starting a worker is one command that writes the record itself: a status written by hand
/// beside it is the half-done start the command exists for.
#[test]
fn the_hub_starts_a_worker_with_adj_task_start() {
    let spawn = part("adj-hub", "worker-spawn");
    assert!(spawn.contains("adj task start --id {task_id}"), "{spawn}");
    for by_hand in ["--status dispatched", "--status pr", "adjutant work --"] {
        assert!(!spawn.contains(by_hand), "{by_hand}: {spawn}");
    }
}

/// A second record for a worktree cannot match the conversation saved for the first, and leaves
/// that task outstanding.
#[test]
fn an_existing_worktree_s_own_record_is_looked_for_before_one_is_made() {
    let existing = part("adj-hub", "existing-worktree");
    let looks = existing
        .find("adj task list --worktree '{worktree}' --json")
        .expect("the worktree's record is not looked for");
    let makes = existing.find("adj task add").expect("no record is made");
    assert!(looks < makes, "{existing}");
}

/// The hub writes this note when a start fails, and `adj task next` skips a task by it. Two
/// copies of one string drift apart silently; this pins the procedure's wording, and a test
/// in `transport::cli::task` holds `task::COULD_NOT_START` to it (a leaf cannot name the constant).
#[test]
fn the_note_a_failed_start_leaves_is_the_one_the_queue_skips() {
    let hub = find("adj-hub").unwrap().raw_content;
    let written = "\"Could not start: {reason}\"";
    for heading in [
        "### 3. Create the worktree",
        "### A request from the dashboard (`kind: request`)",
    ] {
        let text = flow(&step(hub, heading));
        assert!(
            text.contains(written),
            "{heading} does not write {written}: {text}"
        );
    }
}

/// The board's form sends the person's words only. The hub has to read them, write the reading
/// to the record and confirm on a gate before anything starts; the gate's answers have to
/// reach the same route, and the request must no longer be taken as answered by a form.
#[test]
fn a_request_from_the_form_is_read_and_confirmed_before_anything_starts() {
    let hub = find("adj-hub").unwrap().raw_content;
    let dashboard = flow(&step(
        hub,
        "### A request from the dashboard (`kind: request`)",
    ));
    for needle in [
        "## Read first",
        "Nothing is started, filed or created before the gate below is answered",
        "adj task update --id {task_id}",
        "--read",
        "--take-title",
        "adj task update --id {task_id} --title -",
    ] {
        assert!(dashboard.contains(needle), "missing {needle}: {dashboard}");
    }
    // Every value that goes inside quotes is tested before a command is built.
    for needle in [
        "the same characters `adj` refuses",
        "lowercase `[a-z0-9-]`",
        "is the second check, not the first",
        "take the kind, parent, issue URL, base",
        "no open `dispatch` gate for the task",
        "Make each choice id encode the value it stands for",
        "adj task update --id {task_id} --read --auto-start true",
    ] {
        assert!(dashboard.contains(needle), "missing {needle}: {dashboard}");
    }
    let answers = flow(&between(
        hub,
        "### The answer to a gate the hub opened (`kind: gate`)",
        "#### The answer to a plan for Jules",
    ));
    assert!(answers.contains("**`choice`**"), "{answers}");
    assert!(
        answers.contains("instead of starting directly"),
        "{answers}"
    );
    assert!(
        answers.contains("adj task update --id {task_id} --read --auto-start true"),
        "{answers}"
    );
    assert!(answers.contains("§board-request"), "{answers}");
    let line = hub
        .lines()
        .find(|l| l.starts_with("- `request` →"))
        .unwrap();
    assert!(!line.contains("from Step 2"), "{line}");
}

/// A free slot is filled from `adj task next`, not by re-deriving its rule from a listing.
#[test]
fn a_free_slot_is_filled_from_adj_task_next() {
    let hub = find("adj-hub").unwrap().raw_content;
    let slot = flow(&between(
        hub,
        "#### When a worker slot frees up, start the next",
        "### Step 2: Collect",
    ));
    assert!(slot.contains("adj task next --json"), "{slot}");
    assert!(slot.contains("needsDispatchGate"), "{slot}");
    assert!(!slot.contains("adj task list --status queued"), "{slot}");
}

/// A brief the hub writes without `--language` says `-` where the person's language was
/// known, and the worker then writes the board's text in whichever language it guesses.
#[test]
fn every_brief_command_in_the_hub_procedure_passes_the_language() {
    let raw = find("adj-hub").unwrap().raw_content;
    let commands: Vec<&str> = raw
        .lines()
        .map(str::trim_start)
        .filter(|line| line.starts_with("adj task brief --"))
        .collect();
    assert!(commands.len() >= 3, "{commands:?}");
    for command in commands {
        assert!(
            command.contains("--language '{language}'"),
            "this brief command leaves the language out: {command}"
        );
    }
    assert!(raw.contains("`settings.language`"));
}

/// Tasks with unknown status or item id from failed lookups must not be offered as candidates,
/// and directly named tasks must fail closed if fresh lookups fail.
///
/// Without this, offering a task whose board status failed to load could hand out a task
/// that is already in progress, starting conflicting work.
#[test]
fn picking_a_task_never_offers_a_row_whose_lookup_failed() {
    let raw = find("adj-hub").unwrap().raw_content;
    let pick = step(raw, "### 1. Pick the task");
    let pick_flowed = flow(&pick);
    assert!(
        pick_flowed.contains("not offered as a candidate"),
        "the pick step does not exclude rows with unknown status or item: {pick}"
    );
    assert!(
        pick_flowed.contains("say which lookup failed and stop"),
        "the pick step does not fail closed when a direct lookup fails: {pick}"
    );
    // The same issue can sit on two boards: with one board's list failed, the row kept
    // from the other may show it as not started while the failed board has it in progress.
    assert!(
        pick_flowed.contains(
            "before §claim always fetch the chosen task directly, and stop if that fails"
        ),
        "a candidate is claimed while a source that may hold it failed: {pick}"
    );
    assert!(
        pick_flowed.contains(
            "Which lookups failed is read from the collection's \"Lookups that failed\" line"
        ),
        "the pick step does not say where it learns of a failed list: {pick}"
    );
    assert!(
        pick_flowed.contains("Read its status on every board it is on")
            && pick_flowed.contains("whether or not the item id is needed")
            && pick_flowed.contains("and `[0]`, so that every board's item comes back")
            && pick_flowed.contains("or a `nodes(ids:)` call for one board"),
        "the direct fetch reads only the board the kept row came from: {pick}"
    );
    assert!(
        pick_flowed.contains("When the hub fetches these itself, a lookup that fails is read as §dashboard-collect says"),
        "a list the hub fetches itself has no failure rule: {pick}"
    );
}

/// Creation is one command that resolves the base and runs `postCreate` (#114). A bare
/// `git worktree add` or a hand-run base check left in the step is a second set of rules that
/// can drift from the command's.
#[test]
fn worktree_step_calls_adj_worktree_add_and_contains_no_git_worktree_add() {
    let raw = find("adj-hub").unwrap().raw_content;
    let create = step(raw, "### 3. Create the worktree");
    let create_flowed = flow(&create);
    assert!(
        create_flowed.contains("adj worktree add"),
        "worktree step does not call adj worktree add: {create}"
    );
    assert!(
        !create.contains("git -C '{main}' worktree add"),
        "worktree step still contains git -C '{{main}}' worktree add: {create}"
    );
    assert!(
        !create_flowed.contains("git rev-parse --verify")
            && !create_flowed.contains("git branch -r --list"),
        "worktree step still resolves the base by hand: {create}"
    );
}

/// `adj worktree add` has already run `postCreate`, so telling the hub to run it does it twice.
#[test]
fn a_session_request_does_not_run_post_create_again() {
    let session = part("adj-hub", "session-request");
    assert!(!session.contains("postCreate"), "{session}");
    // `adj jules prepare` does not run it, so the switch to a worker still has to.
    let switch = part("adj-hub", "jules-to-worker");
    assert!(switch.contains("Run the config's `postCreate`"), "{switch}");
}

/// Two owners' boards can share a number, so the number alone moves the other board's item.
#[test]
fn a_board_item_is_never_selected_by_project_number_alone() {
    let claim = flow(&part("adj-hub", "claim"));
    assert!(claim.contains("project { id }"), "{claim}");
    assert!(!claim.contains(".project.number"), "{claim}");

    let sources = flow(&part("adj-hub", "task-sources"));
    for needle in [
        "project { number owner { ... on User { login } ... on Organization { login } } }",
        "select(.project.number == <projectNumber> and (.project.owner.login // \"\" | ascii_downcase) == (\"<projectOwner>\" | ascii_downcase))",
    ] {
        assert!(sources.contains(needle), "lacks {needle}: {sources}");
    }
}

/// The name a person gives goes on a command line, so both places that put it there say what it
/// has to be, and the choice of a session is read from its own line only.
#[test]
fn an_agent_is_passed_only_when_named_and_registered() {
    for section in ["task-record", "session-request"] {
        let text = part("adj-hub", section);
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(text.contains("key of `settings.agents`"), "{text}");
        assert!(text.contains("--agent '{"), "{text}");
    }
    let session = part("adj-hub", "session-request");
    assert!(session.contains("`## Chosen agent`"), "{session}");
    assert!(session.contains("`## Agent` is not a choice"), "{session}");
    assert!(session.contains("`## Chosen agent` wins"), "{session}");
    // The other places a person can name one after the record is there.
    for section in ["jules-to-worker", "gate-answer", "request-start"] {
        let text = part("adj-hub", section);
        assert!(text.contains("--agent"), "{text}");
    }
}
