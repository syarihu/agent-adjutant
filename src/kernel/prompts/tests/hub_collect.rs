//! Collecting the dashboard's and a parent's rows: the recipes, columns, age and failed lookups.

use super::fixtures::*;
use crate::kernel::prompts::*;

/// Reading a parent's children is the one step that differs per tracker.
///
/// Everything else in this section is tracker-independent, so a single recipe written
/// for whichever tracker was in front of the author would have been invisible until a
/// repository on another one stood a hub up — and then it fails as an empty list, which
/// reads exactly like a parent with nothing under it.
#[test]
fn a_parent_s_children_are_fetched_by_the_tracker_that_holds_them() {
    let fetch = step(
        find("adj-hub").unwrap().raw_content,
        "### Fetching what sits under the parent",
    );
    assert_once_in(&fetch, "/sub_issues", "no recipe for GitHub sub-issues");
    // The board holds statuses, not the parent-child relation, so the same sub-issue
    // call serves both GitHub types and only the status lookup is board-specific.
    assert_once_in(
        &fetch,
        "Parenthood is an attribute of the issue",
        "the board is treated as the owner of the parent-child relation",
    );
    assert_once_in(
        &fetch,
        "`parent = {parent key}`",
        "no recipe for Jira subtasks",
    );
    // The concrete form of "Do not invent an order": a sorted list read as a running order.
    assert_once_in(
        &fetch,
        "Do not add `ORDER BY`",
        "the Jira query sorts the children, which reads as a running order",
    );
    assert_once_in(
        &fetch,
        "pass the parent's id to `mcp__linear__list_issues`",
        "no recipe for Linear sub-issues",
    );
    // Pull requests are the exception: they land in the code repository whichever
    // tracker the tasks live in, so branching there would be four copies of one answer.
    assert_once_in(
        &fetch,
        "PRs are looked for in the one code repository, whatever the type",
        "the PR lookup branches by tracker as well",
    );
}

/// Nobody handed the hub the parent task, so the agent it sends has to go and get it.
///
/// The section reversed the identifier back to a *source* and stopped there, while the
/// brief the collector is given asked for the parent's title and URL — two things a key
/// alone does not carry, and for Jira an URL the same file forbids assembling. Resolving
/// it in the hub would have cost a lookup in the one block startup is allowed, so the
/// agent that is already going to the tracker does it.
#[test]
fn the_agent_that_collects_a_parent_s_children_resolves_the_parent_itself() {
    let raw = find("adj-hub").unwrap().raw_content;
    let startup = step(raw, "### Read at startup");
    let startup_flowed: String = flow(&startup);
    assert!(
        startup_flowed.contains("The hub hands over only the identifier and the source information the reverse lookup found"),
        "the hub is left to resolve the parent before it can wait: {startup}"
    );
    assert!(
        startup_flowed.contains("is fetched by the collection agent"),
        "nobody is told to read the parent task itself: {startup}"
    );
    // And the recipes have to exist, per tracker, or the collector is being asked for
    // something the procedure never shows it how to get.
    let fetch = step(raw, "### Fetching what sits under the parent");
    let fetch_flowed: String = flow(&fetch);
    assert!(
        fetch_flowed.contains("Fetching the parent itself"),
        "the fetch step reads the children of a parent it never reads: {fetch}"
    );
    assert!(
        fetch_flowed.contains("--jq '{title, html_url, node_id}'"),
        "no URL for a GitHub parent: {fetch}"
    );
    // Jira's is the one that cannot be worked around by assembling a URL out of the key.
    assert!(
        fetch_flowed.contains("use the `webUrl` that comes back as it is"),
        "the Jira parent's URL is built rather than read: {fetch}"
    );
    // Linear needs a third thing: `list_issues` takes the parent's internal id, and the
    // identifier is a key.
    assert!(
        fetch_flowed.contains("mcp__linear__get_issue"),
        "no way to turn a Linear key into the parent: {fetch}"
    );
    assert!(
        fetch_flowed
            .contains("Also take the parent's id here, which is needed to fetch what is under it"),
        "the Linear parent's id is never obtained: {fetch}"
    );
    // The brief must not go back to asking for what the hub does not have.
    let brief = section(
        raw,
        "## Appendix — Brief for the parent task collection agent",
    );
    let brief_flowed: String = flow(&brief);
    assert!(
        !brief_flowed.contains("{parent task title}"),
        "the brief asks the hub for a title it cannot fill in: {brief}"
    );
    assert!(
        !brief_flowed.contains("{parent task URL}"),
        "the brief asks the hub for an URL it cannot fill in: {brief}"
    );
    assert!(
        brief_flowed.contains("The parent task's title and URL are not handed over"),
        "the brief never says who resolves the parent: {brief}"
    );
}

/// `startupDashboard: false` has to reach four places, and the drift between them is the
/// failure this guards.
///
/// A setting is a promise made by the binary and kept by the prose: the resolver can be
/// asked whether it is `false` and answer perfectly while the hub collects anyway,
/// because nothing in its procedure ever reads the answer. So the four places are pinned
/// here rather than left to whoever edits the file next.
///
/// The one that matters most is "Read at startup". A hub scoped to a parent task replaces
/// the startup step with its own, which means a change made to the step and not to the
/// replacement turns the setting off for repo hubs and leaves it on for parent-task hubs
/// — the same config, two behaviours, and nothing that fails.
#[test]
fn turning_the_startup_collection_off_reaches_both_kinds_of_hub_and_stops_there() {
    let raw = find("adj-hub").unwrap().raw_content;

    // The startup step is a numbered item rather than a heading, so it is bounded by its
    // neighbour: `section` on the `##` above it would read every step in the block, and
    // a phrase in step 5 would answer for step 3.
    let step3 = between(raw, "3. **Decide first, from", "4. **Empty the inbox");
    let step3_flowed = flow(&step3);
    assert!(
        step3_flowed.contains(
            "If `settings.startupDashboard` is `false`, do not send the collection agent"
        ),
        "the startup step collects whatever the setting says: {step3}"
    );
    before(
        &step3,
        "`settings.startupDashboard`, whether to send collection",
        "do not wait for the result",
    );
    // Naming the tab is not collecting. Dropped along with the collector it would leave
    // a tab nobody can tell from any other, for a saving of nothing.
    assert!(
        step3_flowed
            .contains("Name the tab (`adjutant title`) even when not sending the collection"),
        "turning the collection off also stops the hub naming its tab: {step3}"
    );

    // The parent-task hub's replacement for that step.
    let parent = step(raw, "### Read at startup");
    let parent_flowed = flow(&parent);
    assert!(
        parent_flowed
            .contains("If `settings.startupDashboard` is `false`, do not send it here either"),
        "a parent-task hub collects at startup however the setting is set: {parent}"
    );
    before(
        &parent,
        "whether to send it is still decided in Step 3",
        "do not wait for the result",
    );

    // Having not collected, the hub has to say so — and say how to get the listing. Left
    // out, the person reads "being collected" and waits for a subagent that was never sent.
    let step5 = between(raw, "5. **Start waiting.**", "## A hub for a parent task");
    let step5_flowed = flow(&step5);
    assert!(
        step5_flowed
            .contains("that the list was not collected, and that saying \"list\" collects it"),
        "the hub goes to wait without saying the listing is not coming: {step5}"
    );
    // "Being collected" is the one sentence that must never be reachable unconditionally.
    before(
        &step5,
        "depends on whether step 3 sent the collection",
        "say you are waiting and the list is being collected",
    );

    // And the on-demand route is explicitly *not* gated. The setting exists to stop a
    // collection nobody asked for; a procedure that read it as "this hub does not do
    // listings" would take the feature away instead of the automatic part of it.
    let dashboard = flow(&section(raw, "## Dashboard — listing and cleanup"));
    assert!(
        dashboard.contains("only the startup one can be turned off in the config"),
        "the dashboard section never says the startup collection can be turned off"
    );
    assert!(
        dashboard.contains("When a person says \"list\", it is not turned off"),
        "the setting reads as gating the listing itself, not just the startup one"
    );
}

/// A parent task listing has an age, and readers re-collect when it goes stale.
///
/// The hub lives all day, and other people under the same parent file and close issues
/// constantly. A listing taken in the morning has no age, so an issue filed an hour ago is
/// missing from it; when asked to split, the hub proposes it again, gets approval, and
/// files a duplicate. The cost of re-collecting is one sub-agent run of tens of seconds
/// without blocking the hub, while acting on a stale listing creates duplicate issues or
/// steps on someone else's newly claimed task without anyone being told.
///
/// This test pins:
/// 1. The collection brief records `Taken at:` before fetching, without altering machine-row shapes.
/// 2. "### Read at startup" states the 10-minute age bound and fails closed on missing,
///    unreadable, or future times.
/// 3. "### When asked to split it" qualifies the listing with the age before "use that list as it is"
///    and sends the collection again when it is older.
/// 4. "When handing on to start" fetches that one row again on the spot when the listing is older.
#[test]
fn a_parent_task_listing_has_an_age_and_readers_recollect_a_stale_one() {
    let raw = find("adj-hub").unwrap().raw_content;

    // 1. The collection brief records when it was taken, outside the machine rows.
    let brief = section(
        raw,
        "## Appendix — Brief for the parent task collection agent",
    );
    let brief_flowed = flow(&brief);
    assert!(
        brief_flowed.contains("Taken at:"),
        "the collection brief does not instruct the agent to record `Taken at:`: {brief}"
    );
    let parent_row = brief
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("{\"kind\": \"parent\""))
        .expect("machine-row template starting with {\"kind\": \"parent\"");
    assert_eq!(
        parent_row,
        r#"{"kind": "parent", "key": "{parent key}", "title": "{title}", "url": "{URL}"}"#,
        "the parent row changed shape; the time belongs in a report line of its own"
    );
    let subtask_row = brief
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("{\"kind\": \"subtask\""))
        .expect("machine-row template starting with {\"kind\": \"subtask\"");
    assert_eq!(
        subtask_row,
        r#"{"kind": "subtask", "identifier": "{identifier}", "key": "{KEY-number}", "item": "{project item id or -}", "status": "{status}", "assignee": "{assignee or -}", "branch": "{resolved branch}", "title": "{title}", "url": "{URL}", "pr": "{PR number or -}", "prState": "{PR state or -}", "worktree": "{worktree path or -}"}"#,
        "the subtask row changed shape; the time belongs in a report line of its own"
    );

    // 2. "### Read at startup" states the 10-minute age and the fail-closed case.
    let startup = step(raw, "### Read at startup");
    let startup_flowed = flow(&startup);
    assert!(
        startup_flowed.contains("takes a fresh one when it is older than 10 minutes"),
        "the startup step does not state the 10-minute age bound: {startup}"
    );
    assert!(
        startup_flowed.contains(
            "missing, cannot be read, or lies in the future counts as older than 10 minutes"
        ),
        "the startup step does not fail closed on an unreadable or future age: {startup}"
    );

    // 3. "### When asked to split it" qualifies by age before "use that list as it is",
    // and sends the collection again when older.
    let split = step(raw, "### When asked to split it");
    let split_flowed = flow(&split);
    before(
        &split,
        "check its age by its `Taken at` line: when that is within 10 minutes",
        "use that list as it is",
    );
    assert!(
        split_flowed.contains(
            "when it is older (or the line is missing or cannot be read), send the same collection again"
        ),
        "the split step does not say to send the collection again when older: {split}"
    );

    // An approval can outlive the listing it was given on: the split re-collects before
    // filing, or the duplicate this test is about is filed one question later.
    assert!(
        split_flowed.contains("collect again and wait for it before filing"),
        "the split files from a listing that went stale while approval was open: {split}"
    );

    // Filing goes one at a time, so a long run of pieces can outlive the listing part-way.
    assert!(
        split_flowed.contains("The same check comes before each piece"),
        "only the first piece of a split is checked against the listing's age: {split}"
    );
    assert!(
        split_flowed.contains("collect again, wait for it, and match the pieces not yet filed"),
        "a stale listing part-way through filing is not waited for and matched: {split}"
    );
    assert!(
        split_flowed.contains("the ones already filed stay filed"),
        "nothing says what becomes of the pieces filed before the listing went stale: {split}"
    );

    // A child someone else took since the listing was named by its number; the fresh row
    // has to be read by where it now sorts, or the assignment check never fires for it.
    assert!(
        startup_flowed.contains("a numbered child now assigned to someone else is held by others"),
        "a re-fetched row is still read as the candidate it was: {startup}"
    );

    // A re-collection whose arrival ends at a summary leaves the approved split unfiled.
    assert!(
        split_flowed
            .contains("A collection re-sent for a split in hand carries on here when it arrives"),
        "a re-collection for a split ends at a summary: {split}"
    );
    assert!(
        flow(raw).contains("except a parent collection re-sent for a split in hand"),
        "the waiting rule still ends every collection at a summary"
    );

    // A child closed since the listing was shown has no PR for the bullets below to stop on.
    assert!(
        startup_flowed.contains("with no PR is not started"),
        "a re-fetched child that was closed meanwhile is started anyway: {startup}"
    );

    // 4. The start route fetches that one row again when the listing is older than the age.
    assert!(
        startup_flowed.contains(
            "**If the listing is older than 10 minutes** (the age set out in §listing-rules), **fetch that one row again on the spot**"
        ),
        "the start route does not say to fetch that one row again on the spot when older: {startup}"
    );
}

/// Every column of the sub-issue row is read by a step further down.
///
/// The call started life as number, title and state — enough to print a list and nothing
/// else. The URL the report's machine-readable rows require, the node id the board's
/// status query is addressed by, and the repository that decides which `issueKeys` entry
/// keys a child all come back from that same call, and none of them is recoverable
/// afterwards without another round trip per child.
#[test]
fn a_sub_issue_row_carries_the_columns_its_readers_need() {
    let fetch = step(
        find("adj-hub").unwrap().raw_content,
        "### Fetching what sits under the parent",
    );
    let flowed: String = flow(&fetch);
    assert!(
        flowed.contains("{number, title, state, html_url,"),
        "the sub-issue rows carry no URL: {fetch}"
    );
    assert!(
        flowed.contains("html_url, node_id,"),
        "the sub-issue rows carry no node id: {fetch}"
    );
    assert!(
        flowed.contains("repo: (.repository_url"),
        "the sub-issue rows carry no repository: {fetch}"
    );
    // The node id is dead weight unless the step that spends it says so.
    assert!(
        flowed.contains("Pass the `node_id` from above"),
        "nothing says what the node id is collected for: {fetch}"
    );
    // And spending it is not optional. The call was introduced as "if the board status is
    // needed too", while the collector's row demands a project item id and "2. Claim it"
    // says not to fetch one twice — so a collector that reads this as optional hands back
    // `-` and the claim step pays for a GraphQL round trip it was told it would not need.
    assert!(
        flowed.contains("run one `nodes(ids:)`"),
        "the board call a `github-project` row depends on is optional: {fetch}"
    );
    assert!(
        flowed.contains("the **project item id** comes only from there"),
        "nothing says the item id has no other source: {fetch}"
    );
    // A list cut off at the page boundary is indistinguishable from a short one, which
    // is the same reason this file gives for raising the board search's `--limit`.
    assert!(
        flowed.contains("gh api --paginate repos/"),
        "the sub-issue list stops at the first page: {fetch}"
    );
    assert!(
        flowed.contains("follow `nextPageToken` for the rest"),
        "the Jira subtask search stops at the first page: {fetch}"
    );
}

/// The branch a subtask's PR is on is a convention, so it is resolved rather than spelled.
///
/// Both the PR lookup and the worktree match were written against `{user}/{key}`, which is
/// only the default: a source carrying its own `branchPattern` produces something else, and
/// `--head` is an exact match, so a subtask with a PR and a worktree was listed as having
/// neither. Matching on "whether the branch name contains the key" instead traded that for the
/// opposite error — `ALPHA-1` is a substring of `ALPHA-10`, so a subtask picks up its
/// neighbour's worktree, which is worse: it reads as started work and the number beside it
/// disappears. The convention has one owner, and `adj worktree-path` is who answers for it —
/// the same call "3. Create the worktree" makes, so the expectation and the real branch come
/// out of one place.
#[test]
fn a_subtask_s_branch_is_resolved_from_the_convention_rather_than_spelled_out() {
    let raw = find("adj-hub").unwrap().raw_content;
    let fetch = step(raw, "### Fetching what sits under the parent");
    let fetch_flowed: String = flow(&fetch);
    assert!(
        fetch_flowed.contains("Resolve the branch per child"),
        "the branch is still assumed to have one shape for every child: {fetch}"
    );
    assert!(
        fetch_flowed.contains("adj worktree-path --name"),
        "nothing resolves a child's branch from the convention: {fetch}"
    );
    // Linear is the exception the source recipe already carved out: its branch is a field
    // on the issue, not a pattern, so running it through the convention invents a name the
    // tracker will never show anyone.
    assert!(
        fetch_flowed.contains("Do not run it for `linear`"),
        "a Linear child's branch is rebuilt instead of read: {fetch}"
    );
    assert!(
        fetch_flowed.contains("Do not drop `gitBranchName`"),
        "the Linear fetch drops the field its branch comes from: {fetch}"
    );
    // And the resolved value is what the lookup is given. Leaving the literal
    // `{user}/{subtask key}` in the command keeps the exact-match defect while the
    // paragraph above claims it is fixed.
    assert!(
        fetch_flowed.contains("--head '{resolved branch}'"),
        "the PR lookup still spells the branch out by hand: {fetch}"
    );
    // The remaining gap is now only the PR whose branch left the convention entirely. Kept
    // because the caveat is what stops "no PR" being read as "not started".
    assert!(
        fetch_flowed.contains("`--search` looks at the title and body, not the branch name"),
        "the fallback search is left looking like it covers the gap: {fetch}"
    );

    // The collector matches worktrees against the same resolved value, and by equality.
    let brief = section(
        raw,
        "## Appendix — Brief for the parent task collection agent",
    );
    let brief_flowed: String = flow(&brief);
    assert!(
        brief_flowed.contains("an exact string match with the resolved branch"),
        "the collector matches worktrees by something other than the resolved branch: {brief}"
    );
    // Named as a ban, because containment is the reading a reader arrives at on their own
    // once the shapes stop being uniform — and it is wrong in the silent direction.
    assert!(
        brief_flowed.contains("Do not look for whether the key is contained"),
        "the collector may match a worktree by key containment: {brief}"
    );
    assert!(
        brief_flowed.contains("`ALPHA-1` would match `ALPHA-10`"),
        "nothing says why containment matching is wrong: {brief}"
    );
    // `git worktree list --porcelain` prints `branch refs/heads/x`, so equality against a
    // short branch name matches nothing at all on the machine with no convention tool.
    assert!(
        brief_flowed.contains("strip `refs/heads/` first if present"),
        "the equality match is defeated by the ref prefix git prints: {brief}"
    );
    // Equality has one failure mode of its own: a worktree created under a convention this
    // resolution does not reproduce now matches nothing, silently. Reporting the leftovers
    // is the only signal that proctor and `worktree-path` have drifted apart.
    assert!(
        brief_flowed.contains("Put worktrees that matched no subtask"),
        "a worktree matching no child is dropped, hiding a drifted convention: {brief}"
    );
    // The collector reporting it is only half: the hub's own display list named five
    // groups and none of them was this one, so the line arrived and was printed by
    // nobody — the signal that proctor and `worktree-path` disagree, produced and
    // then dropped one step before the person who can act on it.
    let startup = step(raw, "### Read at startup");
    let startup_flowed: String = flow(&startup);
    assert!(
        startup_flowed.contains("Worktrees that matched no subtask"),
        "the hub has nowhere to print the worktrees that matched no child: {startup}"
    );
    // The row is the only channel to the hub, so the resolved branch has to travel on it —
    // as a column of the row, not merely as a word in the prose beside it.
    assert!(
        brief_flowed.contains(
            "\"status\": \"{status}\", \"assignee\": \"{assignee or -}\", \"branch\": \"{resolved branch}\", \"title\": \"{title}\""
        ),
        "the row the collector returns has no column for the resolved branch: {brief}"
    );
    assert!(
        brief_flowed.contains("**Always include `{resolved branch}` too**"),
        "the branch column is optional, so it is the one that gets dropped: {brief}"
    );
}

/// A subtask row carries one PR chosen by the collapse rule, and the readers agree on it.
///
/// When a branch had several PRs, `--state all` returned every one of them (open, merged,
/// closed), and the collector put whatever it picked into the subtask row. The readers
/// then disagreed: the sorting rules expected a merged PR under Done and an open one
/// under In progress, but the handoff stopped starting for any row with a PR — even merged
/// or closed. The collapse rule picks an open PR before a merged one before a closed one,
/// and the startup readers agree on what each state means.
#[test]
fn a_branch_with_several_prs_collapses_to_one_the_readers_agree_on() {
    let raw = find("adj-hub").unwrap().raw_content;

    let fetch = step(raw, "### Fetching what sits under the parent");
    let fetch_flowed = flow(&fetch);
    assert!(
        fetch_flowed.contains(
            "an open PR before a merged one before a closed one, and within the same state the newest (the highest PR number)"
        ),
        "the fetch step does not state the PR collapse rule: {fetch}"
    );

    let brief = section(
        raw,
        "## Appendix — Brief for the parent task collection agent",
    );
    let brief_flowed = flow(&brief);
    assert!(
        brief_flowed.contains(
            "an open PR before a merged one before a closed one, and within the same state the newest (the highest PR number)"
        ),
        "the collector brief does not state the PR collapse rule: {brief}"
    );
    assert!(
        brief_flowed.contains("`OPEN`, `MERGED` or `CLOSED`"),
        "the collector brief does not specify PR state values: {brief}"
    );

    let startup = step(raw, "### Read at startup");
    let startup_flowed = flow(&startup);
    assert_once_in(
        &startup,
        "or those whose `prState` is `MERGED`",
        "Done does not check that prState is MERGED",
    );
    assert!(
        startup_flowed.contains("those with a worktree, a `prState` of `OPEN`"),
        "In progress does not read an OPEN PR as in flight: {startup}"
    );
    assert!(
        startup_flowed.contains("A `CLOSED` PR alone does not make a row in progress"),
        "In progress does not exclude a CLOSED PR: {startup}"
    );
    assert!(
        startup_flowed.contains("For a row whose `prState` is `OPEN` but which has no worktree"),
        "startup handoff does not restrict the worktree stop to OPEN PRs: {startup}"
    );
    assert!(
        startup_flowed.contains("a `MERGED` row is done"),
        "startup handoff does not handle a MERGED row: {startup}"
    );
    assert!(
        startup_flowed.contains("A `CLOSED` row does not stop the start"),
        "startup handoff does not handle a CLOSED row: {startup}"
    );
    // A closed or merged PR's branch can still be on the remote, and `-b` from the base
    // then cuts a branch of the same name the worker cannot push.
    before(
        &startup,
        "starts only once its branch is gone from the remote",
        "A `CLOSED` row does not stop the start",
    );
    // A `CLOSED` row sorts under "next candidates" and a `MERGED` one under "done", so the
    // check must not sit inside the bullet that only covers rows named from "in progress".
    assert!(
        startup_flowed.contains(
            "- **A row whose `prState` is `MERGED` or `CLOSED` and which has no worktree, wherever it is listed**"
        ),
        "the remote-branch check only covers rows named from in progress: {startup}"
    );
    // A fetch that failed leaves no tracking ref to list, and the empty answer would read
    // as "gone" for a branch that is still there.
    assert!(
        startup_flowed.contains("run `git fetch --prune origin`, and if it fails, say so and stop"),
        "a failed fetch is read as the branch being gone: {startup}"
    );
    assert!(
        startup_flowed.contains("git branch -r --list 'origin/{branch}'"),
        "nothing checks for a branch left on the remote before starting a CLOSED row: {startup}"
    );
    assert!(
        !startup_flowed.contains("For a row with a PR but no worktree"),
        "startup handoff still contains the old rule that blocked any PR: {startup}"
    );
}

/// A collected row travels as one JSON object so no value can split it into wrong fields.
///
/// A separator-split row breaks when a value contains the separator: a task title holding `|`
/// splits its own row and shifts every later field. In the eleven-field parent row, the title
/// sits in the middle, so a pipe in the title moves the issue URL, PR, branch and worktree
/// into neighbouring slots and leaves the hub acting on corrupted data that parses cleanly.
/// Every machine row is therefore one JSON Lines object written by a JSON encoder and read
/// by key.
#[test]
fn a_collected_row_is_one_json_object_so_no_value_can_split_it() {
    let raw = find("adj-hub").unwrap().raw_content;

    let dash_brief = section(
        raw,
        "## Appendix — Brief for the dashboard collection agent",
    );
    let dash_flowed: String = flow(&dash_brief);
    assert!(
        dash_flowed.contains("one JSON object per line"),
        "dashboard brief does not require JSON Lines: {dash_brief}"
    );
    assert!(
        dash_flowed.contains("JSON encoder"),
        "dashboard brief does not require a JSON encoder: {dash_brief}"
    );
    assert!(
        !dash_flowed.contains("`|`-separated"),
        "dashboard brief still mentions `|`-separated: {dash_brief}"
    );
    assert!(
        !dash_flowed.contains("} | {"),
        "dashboard brief still has pipe-separated placeholders: {dash_brief}"
    );

    let parent_brief = section(
        raw,
        "## Appendix — Brief for the parent task collection agent",
    );
    let parent_flowed: String = flow(&parent_brief);
    assert!(
        parent_flowed.contains("one JSON object per line"),
        "parent brief does not require JSON Lines: {parent_brief}"
    );
    assert!(
        parent_flowed.contains("JSON encoder"),
        "parent brief does not require a JSON encoder: {parent_brief}"
    );
    assert!(
        !parent_flowed.contains("`|`-separated"),
        "parent brief still mentions `|`-separated: {parent_brief}"
    );
    assert!(
        !parent_flowed.contains("} | {"),
        "parent brief still has pipe-separated placeholders: {parent_brief}"
    );
    assert!(
        parent_flowed.contains("\"kind\": \"parent\""),
        "parent brief lacks kind: parent row: {parent_brief}"
    );
    assert!(
        parent_flowed.contains("\"title\": \"{title}\""),
        "parent brief subtask lacks title key: {parent_brief}"
    );
    assert!(
        parent_flowed.contains("\"url\": \"{URL}\""),
        "parent brief subtask lacks url key: {parent_brief}"
    );
    assert!(
        parent_flowed.contains("\"assignee\": \"{assignee or -}\""),
        "parent brief subtask lacks assignee key: {parent_brief}"
    );
    assert!(
        parent_flowed.contains("\"branch\": \"{resolved branch}\""),
        "parent brief subtask lacks branch key: {parent_brief}"
    );
    // Worktrees are matched to subtasks by branch, so their key names are fixed too: a
    // collector that invents its own would leave every worktree unmatched.
    for (name, brief) in [("dashboard", &dash_flowed), ("parent", &parent_flowed)] {
        assert!(
            brief.contains(
                "{\"kind\": \"worktree\", \"path\": \"{worktree path}\", \"branch\": \"{branch}\"}"
            ),
            "the {name} brief leaves the worktree row's keys open"
        );
    }

    let display = step(raw, "### Step 3: Display");
    let display_flowed: String = flow(&display);
    assert!(
        display_flowed.contains("take values by key"),
        "Step 3: Display does not say to take values by key: {display}"
    );
    assert!(
        display_flowed.contains("Never split a row on `|` or any other character"),
        "Step 3: Display does not ban splitting on a character: {display}"
    );

    let startup = step(raw, "### Read at startup");
    let startup_flowed: String = flow(&startup);
    assert!(
        startup_flowed.contains("read as JSON by key, as §dashboard-display says"),
        "Read at startup does not point to the Step 3 reading rule: {startup}"
    );

    let pick = step(raw, "### 1. Pick the task");
    let pick_flowed: String = flow(&pick);
    assert!(
        pick_flowed.contains("read by key as §dashboard-display says"),
        "1. Pick the task does not point to the Step 3 reading rule: {pick}"
    );

    let fetch = step(raw, "### Fetching what sits under the parent");
    let fetch_flowed: String = flow(&fetch);
    assert!(
        !fetch_flowed.contains("\\(.title) |"),
        "sub-issue fetch still builds a pipe-separated string: {fetch}"
    );
    // The board recipe the collector runs for `github-project` feeds the same rows, and the
    // task row it becomes needs the URL the query already fetches.
    assert!(
        !raw.contains("\\($i.title) |"),
        "the board's nodes(ids:) recipe still builds a pipe-separated string"
    );
    assert!(
        raw.contains("{identifier: \"\\($i.repository.nameWithOwner)#\\($i.number)\", title: $i.title, url: $i.url,"),
        "the board's nodes(ids:) recipe drops the keys the task row is built from"
    );
}

/// A failed lookup in the parent task collection must not read as "none".
///
/// Looking up a subtask's PR, branch, worktree, or board status can fail due to network errors,
/// missing authentication, or rate limits. Filling missing fields with `-` on failure makes
/// "could not read" look like "looked, and there is none" (`pr: "-"`). The hub would then sort
/// a subtask whose PR is open and in review under "Next candidates" and hand it out a second time.
/// Similarly, whole-list lookup failures must stop the collection rather than reporting "none".
///
/// This test pins:
/// 1. The collection brief appendix records failed lookups as `"?"`, reports them under
///    `Lookups that failed:`, stops on whole-list failures, and qualifies the "none" report.
/// 2. "### Fetching what sits under the parent" states the `?` rule and distinguishes a failed
///    lookup from an empty list from a call that succeeded.
/// 3. "### Read at startup" sorts `?` rows under "**Could not be read**" (never a next candidate)
///    and requires "Next candidates" to have nothing unknown (`?`).
/// 4. "When handing on to start" re-fetches a named `?` row and stops if the fresh lookup fails.
#[test]
fn a_failed_lookup_in_the_parent_task_collection_must_not_read_as_none() {
    let raw = find("adj-hub").unwrap().raw_content;

    // 1. The collection brief appendix records failed lookups as "?", never "-",
    // reports them under "Lookups that failed:", and stops the collection on whole-list errors.
    let brief = section(
        raw,
        "## Appendix — Brief for the parent task collection agent",
    );
    let brief_flowed = flow(&brief);
    assert!(
        brief_flowed.contains("A lookup that failed is `\"?\"`, never `\"-\"`"),
        "the brief does not state that a failed lookup is `\"?\"`, never `\"-\"`: {brief}"
    );
    assert!(
        brief_flowed.contains("Lookups that failed:"),
        "the brief does not instruct reporting `Lookups that failed:`: {brief}"
    );
    assert!(
        brief_flowed.contains("stop the collection and report the error"),
        "the brief does not instruct to stop the collection and report the error on whole-list failure: {brief}"
    );
    before(
        &brief,
        "Fill what is missing with `-`",
        "A lookup that failed is `\"?\"`, never `\"-\"`",
    );

    // The "none" sentence is qualified and no bare old sentence remains.
    assert!(
        !brief.contains("If there are no subtasks at all, write \"none\" and return."),
        "the brief still contains the unqualified old sentence: {brief}"
    );
    assert!(
        brief_flowed
            .contains("If the list was read and holds no subtasks, write \"none\" and return."),
        "the brief does not qualify the empty list condition before writing \"none\": {brief}"
    );

    // 2. "### Fetching what sits under the parent" states the rule for per-row failures vs empty lists.
    let fetching = step(raw, "### Fetching what sits under the parent");
    let fetching_flowed = flow(&fetching);
    assert!(
        fetching_flowed.contains("a lookup that fails is `?`, not `-`"),
        "the fetching step does not state that a lookup that fails is `?`, not `-`: {fetching}"
    );
    assert!(
        fetching_flowed.contains("an empty list from a call that succeeded is none"),
        "the fetching step does not distinguish an empty list from a failed call: {fetching}"
    );

    // 3. "### Read at startup" sorts "?" rows under "**Could not be read**", never offers them as next candidates,
    // and handles whole-list failures.
    let startup = step(raw, "### Read at startup");
    let startup_flowed = flow(&startup);
    assert!(
        startup_flowed.contains("**Could not be read**"),
        "the startup sorting list does not contain **Could not be read**: {startup}"
    );
    assert!(
        startup_flowed.contains("never a next candidate"),
        "the startup sorting list does not mark unreadable rows as never a next candidate: {startup}"
    );
    assert!(
        startup_flowed.contains("with nothing unknown (`?`)"),
        "the Next candidates bullet does not restrict to rows with nothing unknown (`?`): {startup}"
    );
    assert!(
        startup_flowed.contains(
            "If the collection stopped (whole-list failure), say so with the error and list nothing"
        ),
        "the startup step does not handle a whole-list failure: {startup}"
    );

    // 4. Start path ("When handing on to start" inside "### Read at startup") re-fetches a "?" row
    // and stops if the fresh lookup fails.
    assert!(
        startup_flowed
            .contains("if the fresh lookup still fails, say which lookup failed and stop"),
        "the start path does not fail closed when a fresh lookup still fails: {startup}"
    );
    // A `?` carried over from the old row would reach the claim as the item id or
    // `adj worktree add --branch` as the branch, so the re-fetch takes those columns too.
    assert!(
        startup_flowed.contains("A column the old row carried as `?` is not carried"),
        "the start path carries a `?` item or branch from the old row: {startup}"
    );
    assert!(
        startup_flowed.contains("This is decided before \"held by others\""),
        "a `?` row assigned to someone else has no single place in the list: {startup}"
    );
    // A `?` row can sort as in progress (started on the board) and still be named;
    // the re-fetch applies wherever the row is listed, not only under "Could not be read".
    assert!(
        startup_flowed.contains("A row with `?` in any column, wherever it is listed"),
        "only rows under \"Could not be read\" are re-fetched before starting: {startup}"
    );

    // Without who you are, others' children read as yours and are numbered.
    let fetching = step(raw, "### Fetching what sits under the parent");
    assert!(
        flow(&fetching).contains("The same goes for the lookup of who you are above"),
        "a failed lookup of who you are does not stop the collection: {fetching}"
    );
}

/// A failed lookup in the dashboard collection must be recorded as `?` so that the hub can
/// tell it apart from a lookup that found nothing.
///
/// Without this rule, a failed board item lookup or task source search is written as `"-"`,
/// causing the hub to misread an in-progress or assigned task as not started without an item id,
/// or to treat a failed PR or worktree listing as empty ("no open PRs", "no worktrees").
#[test]
fn a_failed_lookup_in_the_dashboard_collection_must_not_read_as_none() {
    let raw = find("adj-hub").unwrap().raw_content;
    let brief = section(
        raw,
        "## Appendix — Brief for the dashboard collection agent",
    );
    let brief_flowed = flow(&brief);
    assert!(
        brief_flowed.contains("A lookup that failed is `\"?\"`, never `\"-\"`"),
        "the brief does not state that a failed lookup is `\"?\"`, never `\"-\"`: {brief}"
    );
    assert!(
        brief_flowed.contains("Lookups that failed:"),
        "the brief does not instruct reporting `Lookups that failed:`: {brief}"
    );
    assert!(
        brief_flowed.contains("`nodes(ids:)`")
            && brief_flowed.contains("\"status\": \"?\"")
            && brief_flowed.contains("\"item\": \"?\""),
        "the brief does not specify the nodes(ids:) rule: {brief}"
    );
    assert!(
        brief_flowed.contains("own open PR list")
            && brief_flowed.contains("never \"no open PRs\"")
            && brief_flowed.contains("worktree listing")
            && brief_flowed.contains("never \"no worktrees\""),
        "the brief does not specify the own PR and worktree listing rules: {brief}"
    );
    before(
        &brief,
        "Fill what is missing with `\"-\"`",
        "A lookup that failed is `\"?\"`, never `\"-\"`",
    );
}

/// The dashboard collect step must state the `?` rule so that a failed source is not
/// mistaken for an empty task list.
///
/// Without this, a collector running the procedure directly or understanding the collection
/// contracts might treat an API error as finding zero tasks, discarding open work.
#[test]
fn the_dashboard_collect_step_tells_a_failed_lookup_from_none() {
    let raw = find("adj-hub").unwrap().raw_content;
    let collect = step(raw, "### Step 2: Collect");
    let collect_flowed = flow(&collect);
    assert!(
        collect_flowed.contains("a lookup that fails is `?`, not `-`"),
        "the collect step does not state that a lookup that fails is `?`, not `-`: {collect}"
    );
    assert!(
        collect_flowed.contains("an empty list from a call that succeeded is none"),
        "the collect step does not distinguish an empty list from a failed lookup: {collect}"
    );
}

/// The dashboard display step must show sections whose lookup failed as unreadable
/// rather than empty.
///
/// Without this, failed lookups for worktrees or open PRs would be presented to the user
/// as if there are none, and tasks with unknown statuses would be displayed as not started.
#[test]
fn the_dashboard_display_shows_a_failed_lookup_as_could_not_be_read() {
    let raw = find("adj-hub").unwrap().raw_content;
    let display = step(raw, "### Step 3: Display");
    let display_flowed = flow(&display);
    assert!(
        display_flowed.contains(
            "Show a section whose lookup failed as \"could not be read\" with the error, never as empty"
        ),
        "the display step does not show failed lookups as could not be read: {display}"
    );
    assert!(
        display_flowed.contains("Lookups that failed"),
        "the display step does not preserve the Lookups that failed line: {display}"
    );
}

/// The hub runs `adj collect --json` for github sources before sending any collection agent,
/// and handles a failed collection without reporting "no tasks".
///
/// The github-family collection is `adj collect`, run in the hub itself.
/// An agent is only sent for `agentSources` (jira / linear), and a failure of the call must
/// be reported as an error rather than mistaking it for finding zero tasks.
#[test]
fn the_hub_collects_github_sources_with_adj_collect_before_any_agent() {
    let collect = part("adj-hub", "dashboard-collect");
    let flowed = flow(&collect);

    assert!(
        flowed.contains("adj collect --json"),
        "dashboard-collect does not name `adj collect --json`: {collect}"
    );
    assert!(
        flowed.contains("adjutant_collect"),
        "dashboard-collect does not name `adjutant_collect`: {collect}"
    );
    assert!(
        flowed.contains("agentSources"),
        "dashboard-collect does not name `agentSources`: {collect}"
    );
    before(&collect, "adj collect", "§brief-dashboard");
    assert!(
        flowed.contains("never as \"no tasks\""),
        "dashboard-collect does not say a failed call is not \"no tasks\": {collect}"
    );
}

/// Startup runs `adj collect` for github sources and sends the collection agent only for jira/linear.
///
/// When startupDashboard is true, the hub runs `adj collect` itself and only sends an agent
/// if `agentSources` is not empty. When false, nothing is collected at startup.
#[test]
fn startup_runs_adj_collect_and_sends_the_agent_only_for_jira_and_linear() {
    let raw = find("adj-hub").unwrap().raw_content;
    let startup = between(
        raw,
        "## On startup (once, before any request arrives)",
        "## Waiting",
    );
    let flowed = flow(&startup);

    assert!(
        flowed.contains("adj collect"),
        "startup step 3 does not name `adj collect`: {startup}"
    );
    assert!(
        flowed.contains("agentSources"),
        "startup step 3 does not name `agentSources`: {startup}"
    );
    assert!(
        flowed.contains("with `startupDashboard` `false` nothing is collected"),
        "startup does not say nothing is collected when startupDashboard is false: {startup}"
    );
}

/// A parent hub collects a github parent task with `adj collect --parent` and keeps the agent for jira / linear.
///
/// GitHub parent tasks are collected directly with `adj collect --parent {parent key} --json` in the hub.
/// A failed call stops the collection and reports the error. For jira and linear parents, the parent
/// collection agent (§brief-parent) is still used.
#[test]
fn a_parent_hub_collects_a_github_parent_with_adj_collect() {
    let list = part("adj-hub", "parent-list");
    let flowed = flow(&list);

    assert!(
        flowed.contains("adj collect --parent"),
        "parent-list does not name `adj collect --parent`: {list}"
    );
    assert!(
        flowed.contains("the collection stopped: say so with its error and list nothing"),
        "parent-list does not say a failed call stopped the collection: {list}"
    );
    assert!(
        flowed.contains("§brief-parent") && flowed.contains("jira") && flowed.contains("linear"),
        "parent-list does not keep §brief-parent for jira / linear: {list}"
    );
}

/// The trigger index points to `adj collect` for dashboard collection and `adj collect --parent` for parent hubs.
#[test]
fn the_index_of_triggers_names_adj_collect() {
    let raw = find("adj-hub").unwrap().raw_content;
    let triggers = section(raw, "## Index of triggers");
    let flowed = flow(&triggers);

    assert!(
        flowed.contains("run `adj collect` → §dashboard-collect"),
        "trigger index does not name `adj collect` with §dashboard-collect: {triggers}"
    );
    assert!(
        flowed.contains("run `adj collect --parent` → §parent-list"),
        "trigger index does not name `adj collect --parent` with §parent-list: {triggers}"
    );
}

/// The collection briefs cover only the sources that `adj collect` does not handle.
///
/// The dashboard brief specifies that only jira and linear sources should be collected,
/// noting that github sources, PRs, and worktrees are already covered by `adj collect`.
/// The parent brief specifies that it is only sent for jira / linear parents.
#[test]
fn the_collection_briefs_are_for_the_sources_adj_collect_does_not_cover() {
    let dash_brief = part("adj-hub", "brief-dashboard");
    let dash_flowed = flow(&dash_brief);
    assert!(
        dash_flowed.contains("- Sources: collect only these taskSources entries:")
            && dash_flowed.contains("were collected by adj collect: do not collect them"),
        "dashboard brief lacks the Sources line naming adj collect: {dash_brief}"
    );

    let parent_brief = part("adj-hub", "brief-parent");
    let parent_flowed = flow(&parent_brief);
    assert!(
        parent_flowed.contains("sent only for a `jira` / `linear` parent"),
        "parent brief intro does not say it is sent only for jira / linear: {parent_brief}"
    );
}
