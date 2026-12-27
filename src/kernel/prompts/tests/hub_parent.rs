//! A hub for a parent task: finding the parent, which children it takes, and what goes in a brief.

use super::fixtures::*;
use crate::kernel::prompts::*;

/// A hub named for a parent task has to go and read that task.
///
/// The machinery for standing one up was already there — an identifier moves the session
/// name, the inbox and the record, and `--tab` opens a tab to put it in — but nothing
/// told the hub that landed there what its own name meant. It started, collected the
/// repository-wide dashboard, and waited: a hub scoped to one parent that could not name
/// a single thing under it.
#[test]
fn a_hub_named_for_a_parent_task_reads_that_task_at_startup() {
    let scoped = section(
        find("adj-hub").unwrap().raw_content,
        "## A hub for a parent task",
    );
    // Matched against the section with its whitespace squeezed, for the reason the
    // base-branch guard above gives: the procedures are hard-wrapped, so re-wrapping a
    // paragraph must not decide whether this holds.
    let flowed: String = flow(&scoped);
    // What tells this hub apart from the repository's own, out of what startup already
    // collected. A section that describes the behaviour without saying who it applies to
    // is one every hub reads as being about itself.
    assert!(
        flowed.contains("A hub whose `adjutant_config` `hub` holds an identifier"),
        "the section never says which hub it is about: {scoped}"
    );
    // The identifier is the key, which is what makes the subject readable without
    // storing it anywhere: reverse the key and the tracker and the repository fall out.
    assert!(
        flowed.contains("The identifier is the parent task's key itself"),
        "the section does not say the identifier is the parent's key: {scoped}"
    );
    assert!(
        flowed.contains("through `issueKeys` to decide the issue's repo"),
        "the section does not reverse the key back to the issue's repository: {scoped}"
    );
    // Three levels, and the third is what says whether a subtask is actually done.
    assert!(
        flowed.contains("parent task → the subtasks under it → the PRs those subtasks opened"),
        "the section does not say how far down to read: {scoped}"
    );
    // The collection is as heavy as the dashboard's and the hub lives as long, so it
    // goes the same way: to a sub-agent, without waiting for it.
    assert!(
        flowed.contains("to a sub-agent") && flowed.contains("do not wait for the result"),
        "the startup step collects in the hub itself: {scoped}"
    );
    // And it asks rather than deciding. "Which next" taken from the tracker's own order
    // keeps the hub out of a dependency model it has no way to be right about.
    assert!(
        flowed.contains("In the order the tracker returned them"),
        "the startup step invents an order for the candidates: {scoped}"
    );
    assert!(
        flowed.contains(
            "A person decides \"this one next\"; what the hub does stops at listing the candidates"
        ),
        "the startup step does not say to leave the ordering to the person: {scoped}"
    );
    // Asking must not mean stopping. "Do not open `AskUserQuestion` on startup" is the
    // repository hub's rule and it holds here for the same reason — a hub waiting on an
    // answer is a hub not reading its inbox.
    assert!(
        flowed.contains("Do not open `AskUserQuestion`"),
        "the startup step stops the hub on a question: {scoped}"
    );
    // Re-read every time. That is what lets several of these run side by side and what
    // makes standing one up again tomorrow land where it left off.
    assert!(
        flowed.contains("Keep no state"),
        "the section does not say to keep no state: {scoped}"
    );
    assert!(
        flowed.contains("Re-read this on every start"),
        "the section keeps state without saying to re-read it: {scoped}"
    );
    // An identifier no source accounts for is not a licence to guess: a hub reporting on
    // the wrong parent is wrong silently.
    assert!(
        flowed.contains("An identifier that matches no source"),
        "the section has no answer for an identifier nothing accounts for: {scoped}"
    );
}

/// The brief's parent line is the payoff: a scoped hub always knows what to put in it.
///
/// "4. Start the worker" fills that line only when the dispatch was handed a parent,
/// and tells the hub not to infer one from a sub-issue link. Left at that, a hub *named*
/// for the parent still dispatched `-` — and its workers went on re-deriving from one
/// subtask the design their siblings had already settled, which is the whole reason the
/// line exists.
#[test]
fn a_hub_named_for_a_parent_task_puts_it_in_every_brief() {
    let dispatch = step(
        find("adj-hub").unwrap().raw_content,
        "### Put your own parent task on every dispatch",
    );
    let flowed: String = flow(&dispatch);
    assert!(
        flowed.contains("write your own parent task's URL into the brief's \"Parent task\" line"),
        "the scoped hub does not fill the brief's parent line: {dispatch}"
    );
    assert!(
        flowed.contains("Not `-`"),
        "the scoped hub is allowed to leave the parent line empty: {dispatch}"
    );
    // A report that names its own parent is the more specific answer, and Step 4 already
    // says which one to take. This must add a default, not overrule that.
    assert!(
        flowed.contains("If the report names a parent task, that wins"),
        "the scoped hub overwrites the parent a report reported: {dispatch}"
    );
    // Having a parent says nothing about where to branch from. Wiring the two together
    // would pick a base nobody asked for.
    assert!(
        flowed.contains("Do not move the branching point"),
        "the scoped hub's parent moves the base branch too: {dispatch}"
    );
    // And the rule has to be reachable from the step that writes the brief: a reader of
    // "4. Start the worker" who stops at "If there is none, `-`" never learns about it.
    let spawn = step(find("adj-hub").unwrap().raw_content, "### 4. ");
    let spawn_flowed: String = flow(&spawn);
    assert!(
        spawn_flowed.contains("in a parent task's hub this is always filled"),
        "the brief step's `-` default does not exempt a hub named for a parent: {spawn}"
    );
}

/// An identifier finds its source however it was typed, because the address already does.
///
/// `slug_for` folds the identifier before it digests it, so `alpha-233` and `ALPHA-233`
/// share one inbox and one record. Had the reverse lookup stayed case-sensitive, the
/// lowercase spelling would have stood a hub up at the right address that could not name
/// its own parent — and reports filed there would have gone unread by a hub sitting on
/// them. Matching without regard to case is also what `adjutant_config` does to find the
/// repository entry beside it.
#[test]
fn an_identifier_finds_its_source_whatever_case_it_was_typed_in() {
    let raw = find("adj-hub").unwrap().raw_content;
    let scoped = section(raw, "## A hub for a parent task");
    let flowed: String = flow(&scoped);
    assert!(
        flowed.contains("Ignore case"),
        "the reverse lookup leaves case undefined: {scoped}"
    );
    assert!(
        flowed.contains("ignoring ASCII case"),
        "the reverse lookup does not say how it matches: {scoped}"
    );
    // Which makes two sources answering to one key reachable — the config only warns
    // about a duplicated key, and it compares the spellings exactly.
    assert!(
        flowed.contains("If it matches several sources, do not pick one"),
        "the reverse lookup picks one of several matching sources: {scoped}"
    );
    // And the offer must not go on claiming the address moves with the spelling.
    let offer = step(raw, "### Offering a hub for a parent task");
    let offer_flowed: String = flow(&offer);
    assert!(
        offer_flowed.contains("The box does not move"),
        "the offer says a drifting spelling files the hub elsewhere: {offer}"
    );
}

/// A source with no board says a task is started with a label, and that has to arrive.
///
/// "started on the board" is the whole in-progress test the classification had, and a
/// plain `github` source has no board for it to read — its own recipe calls a label and an
/// open PR the signal. A started subtask carrying only the label therefore lands in "next
/// candidates", i.e. it is offered as unstarted work. The column has to exist before the
/// classification can consult it: the sub-issue call is the only place the labels are
/// reachable without one more round trip per child.
#[test]
fn a_started_subtask_is_recognised_where_the_source_marks_it_with_a_label() {
    let raw = find("adj-hub").unwrap().raw_content;
    let fetch = step(raw, "### Fetching what sits under the parent");
    let fetch_flowed: String = flow(&fetch);
    assert!(
        fetch_flowed.contains("labels: [.labels[].name]"),
        "the sub-issue rows carry no labels: {fetch}"
    );
    // A column nobody is told the purpose of is a column the next edit deletes.
    assert!(
        fetch_flowed.contains(
            "Labels are the only clue for telling started ones apart on a plain `github` source with no board"
        ),
        "nothing says what the labels are collected for: {fetch}"
    );
    let startup = step(raw, "### Read at startup");
    let startup_flowed: String = flow(&startup);
    assert!(
        startup_flowed
            .contains("On a plain `github` source with no board, those with the in-progress label are in progress too"),
        "a labelled subtask on a boardless source is offered as a candidate: {startup}"
    );
    // And the collector has to put it somewhere the hub reads. The machine-readable row
    // is the only channel between them.
    let brief = section(
        raw,
        "## Appendix — Brief for the parent task collection agent",
    );
    let brief_flowed: String = flow(&brief);
    assert!(
        brief_flowed
            .contains("On a plain `github` source with no board, put the labels in `{status}`"),
        "the label is fetched and then dropped before the hub sees it: {brief}"
    );
}

/// The candidate list the hub printed is the one the number is answered against.
///
/// Handing the answer to "2. Start a task" alone lands in "1. Pick the task", which fetches
/// every `taskSources` entry of the repository and keeps only what is assigned to the user
/// or to nobody. A parent's children are collected under no such condition, so a subtask
/// already assigned to someone else — or one living in a repository the board does not
/// list — is printed as a candidate and then absent from the list the route rebuilds.
/// That list also numbers itself, so the numbers stop meaning the same rows.
#[test]
fn a_number_answered_to_a_parent_hub_is_read_against_the_list_it_printed() {
    let startup = step(find("adj-hub").unwrap().raw_content, "### Read at startup");
    let flowed: String = flow(&startup);
    assert!(
        flowed.contains("The numbers refer to the rows of this list"),
        "the number is answered against some other list: {startup}"
    );
    assert!(
        flowed.contains("do not rebuild the list in §pick-task"),
        "the route re-runs the repository-wide selection: {startup}"
    );
    // The reason has to travel with the rule, or a reader who finds the selection step
    // more thorough overrules it.
    assert!(
        flowed.contains("subtasks assigned to others"),
        "nothing says which candidates the rebuilt list drops: {startup}"
    );
    // And the key alone is not enough to carry: the claim step reads an item id it is
    // told not to fetch twice, which for this hub comes from the collector's rows.
    assert!(
        flowed.contains("Go on to §claim"),
        "the route does not say where the decided key goes instead: {startup}"
    );
    assert!(
        flowed.contains("**that row of the collection's machine rows, whole**"),
        "the claim step is left to re-fetch what the collection already reported: {startup}"
    );
}

/// A parent-task hub checks that a named key is one of its children before starting it.
///
/// A number is checked against the list printed at startup, but a key could come from
/// anywhere. Without checking, starting a foreign key puts this hub's parent URL onto it,
/// so the worker starts under the wrong parent. A key must go through the child check
/// before handing on to start.
#[test]
fn a_named_key_is_checked_before_a_parent_hub_starts_it() {
    let raw = find("adj-hub").unwrap().raw_content;
    let startup = step(raw, "### Read at startup");
    let flowed: String = flow(&startup);
    assert!(
        flowed.contains("first go through §parent-foreign-key"),
        "startup step does not route a named key through the child check: {startup}"
    );
    before(
        &startup,
        "When a person names a key, first go through §parent-foreign-key",
        "only a key found to be a child goes on to \"2. Start a task\"",
    );
    // The waiting paragraph is one way in; a person saying "start ALPHA-999" in plain words
    // is another, and it reaches "1. Pick the task" (which fetches the one key directly)
    // without passing the startup step at all.
    let talk = section(raw, "## When a person talks to you");
    let talk_flowed: String = flow(&talk);
    assert!(
        talk_flowed.contains(
            "In a parent task's hub, a key named to be started goes through §parent-foreign-key first"
        ),
        "a key named in plain words reaches \"2. Start a task\" without the child check: {talk}"
    );
    // An existing worktree's key and a key read from a board request reach a start too.
    let existing = section(raw, "## When asked to work on an existing worktree");
    assert!(
        flow(&existing).contains(
            "In a parent task's hub, check that key as §parent-foreign-key says before step 4"
        ),
        "an existing worktree's task is started under this hub's parent without the child check: {existing}"
    );
    let reading = step(raw, "#### Reading a request");
    assert!(
        flow(&reading).contains(
            "In a parent task's hub, an existing issue the text names to work on is checked as \"A key that is not one of your children\" says, before anything below."
        ),
        "a board request's issue is read into this hub's record without the child check: {reading}"
    );
    // An open point on the dispatch gate is not enough: its approve button starts the task here.
    before(
        &reading,
        "One that is not a child is neither read into this record nor put on a gate",
        "Open a `dispatch` gate with the reading",
    );
}

/// The child check resolves children against a fresh listing or by asking the tracker.
///
/// A listing under 10 minutes with a machine row for the key confirms a child. Stale
/// listings or new keys query the tracker: GitHub via `/parent`, Jira via `fields: ["parent"]`,
/// Linear via `mcp__linear__get_issue`. When lookup fails, it stops rather than starting
/// or forwarding blind. Numbers are never checked this way.
#[test]
fn a_parent_hub_checks_whether_a_key_is_its_child() {
    let raw = find("adj-hub").unwrap().raw_content;
    let step_text = step(raw, "### A key that is not one of your children");
    let flowed: String = flow(&step_text);

    // Fresh listing rule (10 minutes, machine row)
    assert!(
        flowed.contains("within 10 minutes")
            && flowed.contains("machine row whose `key` is the one named")
            && flowed.contains("the parent's own `\"kind\": \"parent\"` row is never a child"),
        "the child check does not define a fresh listing: {step_text}"
    );

    // Tracker lookups: github (/parent), jira (parent), linear
    assert!(
        flowed.contains("issues/{number}/parent") && flowed.contains(".html_url"),
        "missing GitHub /parent lookup in child check: {step_text}"
    );
    assert!(
        flowed.contains("fields: [\"parent\"]") && flowed.contains("parent.key"),
        "missing Jira parent lookup in child check: {step_text}"
    );
    assert!(
        flowed.contains("mcp__linear__get_issue") && flowed.contains("parent's id"),
        "missing Linear parent lookup in child check: {step_text}"
    );

    // Lookup failure fails closed
    assert!(
        flowed.contains("When the lookup fails")
            && flowed.contains("stop. Do not start it and do not forward it"),
        "child check does not stop without starting or forwarding on lookup failure: {step_text}"
    );

    // Numbers are not checked this way
    assert!(
        flowed.contains("A number is never checked this way"),
        "child check does not state that numbers are never checked this way: {step_text}"
    );
}

/// A key that is not a child is handed off to the repository hub without starting.
///
/// The parent hub must not claim it or attach its parent. The forward command uses
/// `env -u ADJUTANT_HUB adj task add --needs-reading --queue` without `--parent`, and tells
/// the person whether the repository hub is present or the request waits in its inbox.
#[test]
fn a_foreign_key_is_forwarded_to_the_repository_hub() {
    let raw = find("adj-hub").unwrap().raw_content;
    let step_text = step(raw, "### A key that is not one of your children");
    let flowed: String = flow(&step_text);

    // Not a child: not started, parent not put on it
    assert!(
        flowed.contains("do not start it and do not put your parent on it"),
        "not a child rule does not forbid starting or attaching parent: {step_text}"
    );

    // Forward command flags
    assert!(
        flowed.contains("env -u ADJUTANT_HUB adj task add --needs-reading --queue"),
        "forward command is missing required flags or env: {step_text}"
    );

    // Command block contains no --parent
    let at = step_text
        .find("```bash")
        .expect("missing command block in child check");
    let block = &step_text[at..];
    let end = block[7..].find("```").expect("unterminated code block");
    let cmd_block = &block[..end + 10];
    assert!(
        !cmd_block.contains("--parent"),
        "forward command block attaches --parent to a foreign task: {cmd_block}"
    );
    // The body is the person's words: in a heredoc a line equal to the delimiter closes it
    // and what follows runs as shell ("Keep task text off the shell").
    assert!(
        !cmd_block.contains("<<") && cmd_block.contains("--body - < '{main}/.claude/"),
        "forward command puts the person's words on the shell instead of reading a file: {cmd_block}"
    );

    // The address and the duplicate are checked before the record is written: a worker record
    // in the main checkout would send it elsewhere, and a request handed over once (an earlier
    // attempt, a re-read board request) must not be added twice.
    before(
        &step_text,
        "env -u ADJUTANT_HUB adjutant config)` prints `\"hub\": null`",
        "env -u ADJUTANT_HUB adj task add --needs-reading",
    );
    before(
        &step_text,
        "has no record whose `body` is the same request",
        "env -u ADJUTANT_HUB adj task add --needs-reading",
    );
    // Every status but the finished ones: a request the repository's hub has already started
    // is no longer queued, and is still the same request.
    assert!(
        flowed.contains("env -u ADJUTANT_HUB adj task list --json)`")
            && flowed.contains("whose `status` is neither `done` nor `cancelled`"),
        "the duplicate check looks at queued records only: {step_text}"
    );
    assert!(
        flowed.contains("there is no command that hands a saved record over again"),
        "a failed forward is followed by adding the same request again: {step_text}"
    );

    // Not running case: handed.present and waits in its inbox
    assert!(
        flowed.contains("handed.present") && flowed.contains("waits in its inbox"),
        "procedure does not explain handed.present or waiting in inbox: {step_text}"
    );
}

/// Parent dispatch is restricted to children, and split routes foreign keys through check.
///
/// Putting the parent task URL on every dispatch must only apply to verified children.
/// When a key is named after splitting, any key not among the newly filed ones must go
/// through the child check first.
#[test]
fn parent_task_dispatch_and_split_guarded_to_children_only() {
    let raw = find("adj-hub").unwrap().raw_content;

    // Put your own parent task on every dispatch: children-only sentence
    let dispatch = step(raw, "### Put your own parent task on every dispatch");
    let dispatch_flowed = flow(&dispatch);
    assert!(
        dispatch_flowed.contains("This applies only to a child"),
        "parent dispatch rule is not qualified to children only: {dispatch}"
    );

    // When asked to split it: new sentence
    let split = step(raw, "### When asked to split it");
    let split_flowed = flow(&split);
    assert!(
        split_flowed.contains(
            "A key that is not one of the keys this split just filed goes through §parent-foreign-key first"
        ),
        "split step does not send foreign keys through the child check: {split}"
    );
}

/// Not rebuilding the list must not mean skipping what the list step does after fetching.
///
/// "1. Pick the task" is a fetch *and* four rules and a question, and "do not rebuild the list" sent
/// the route past all of it. The three that matter here are the ones the parent collection
/// cannot have already applied, because it deliberately asks a wider question than the
/// repository route does: it ignores assignment, and it follows sub-issue links into
/// repositories `issueKeys` never heard of. So a child assigned to someone else was offered
/// as a candidate and claiming it overwrote their assignment on the two trackers that
/// replace rather than append; a child from an unkeyed repository was offered and then
/// stalled at the branch name; and the worker-or-worktree question the worktree step's last
/// line demands an answer to was never asked.
#[test]
fn the_parent_route_keeps_the_selection_step_s_rules_when_it_skips_the_fetch() {
    let startup = step(find("adj-hub").unwrap().raw_content, "### Read at startup");
    let flowed: String = flow(&startup);
    // What exactly is skipped. Without this the reader has one sentence saying "do not
    // rebuild the list" and no boundary on how much of that step it covers.
    assert!(
        flowed.contains("only the list is not rebuilt"),
        "skipping the fetch is still written as skipping the whole step: {startup}"
    );

    // 1. Assignment. The classification has to carry the children the repository route
    // would have filtered out, and it must not number them as work to pick up.
    assert!(
        flowed.contains("**Held by others**"),
        "children assigned to someone else have nowhere to go but next candidates: {startup}"
    );
    assert!(
        flowed.contains("**not numbered**"),
        "a child someone else holds is offered as a candidate to start: {startup}"
    );
    assert_once_in(
        &startup,
        "(or a numbered row the fresh lookup above found assigned to someone else), **confirm once before starting**",
        "the route claims a child someone else holds without asking",
    );
    // The cost of going ahead is not symmetric across trackers, and the confirmation is
    // worth nothing if it does not say so: `--add-assignee` adds, the other two replace.
    assert!(
        flowed.contains("**replace"),
        "the confirmation does not say what claiming costs on Jira and Linear: {startup}"
    );
    assert!(
        flowed.contains("someone else's assignment really does disappear"),
        "nothing says the other person's assignment is lost, not shared: {startup}"
    );

    // 2. Repositories with no key. Same line the dashboard collection already reports, so
    // that a child from an unkeyed repository is accounted for rather than silently listed.
    assert!(
        flowed.contains("No key configured, left out:"),
        "a child from an unkeyed repository is dropped or offered in silence: {startup}"
    );
    assert!(
        flowed.contains("numbering them gets stuck at §worktree"),
        "nothing says why an unkeyed child cannot be numbered: {startup}"
    );

    // 3. The route question. Its answer is read at the end of the worktree step, so a
    // dispatch that never asks arrives there with nothing to branch on.
    assert!(
        flowed.contains("Ask \"leave it to a worker / worktree only\" with `AskUserQuestion`"),
        "the route never asks how far to take the task: {startup}"
    );
    // And it has to be reconciled with the rule two paragraphs above, or the two read as a
    // contradiction and the more emphatic one — the ban — wins.
    assert!(
        flowed.contains("Not opening questions is about startup"),
        "asking here reads as breaking the startup ban on questions: {startup}"
    );
    // The precedent that does skip the question is not comparable, and saying which route
    // it is stops it being copied here.
    assert!(
        flowed.contains("can skip this because on that route starting a worker is settled"),
        "the dispatch route's skip is left looking like a general licence: {startup}"
    );

    // The columns those rules read have to be collected, or the rules have nothing to run
    // on: assignment is not recoverable later without another round trip per child.
    let fetch = step(
        find("adj-hub").unwrap().raw_content,
        "### Fetching what sits under the parent",
    );
    let fetch_flowed: String = flow(&fetch);
    assert!(
        fetch_flowed.contains("assignees: [.assignees[].login]"),
        "the sub-issue rows carry no assignee: {fetch}"
    );
    assert!(
        fetch_flowed.contains("\"assignee\"]"),
        "the Jira subtask search does not ask for the assignee: {fetch}"
    );
    // A column nobody is told the purpose of is a column the next edit deletes.
    assert!(
        fetch_flowed.contains("**`assignees` is needed to sort out \"held by others\"**"),
        "nothing says what the assignees are collected for: {fetch}"
    );
    // Comparing them needs the viewer's own identity, spelled the way each tracker spells
    // it — a display name matches nothing on GitHub and is not unique on Jira.
    assert!(
        fetch_flowed.contains("Who you are is taken in that tracker's terms"),
        "the assignee comparison has no other side: {fetch}"
    );
    // Two of the three name a command or a field; Linear was left at "yourself on Linear",
    // which is not executable — and the comparison it feeds decides "held by others",
    // so on that tracker every child lands on the wrong side of it. No new schema is
    // needed: the list call the source recipe already makes takes `assignee: "me"`.
    assert!(
        fetch_flowed.contains("for `linear`, **run `mcp__linear__list_issues` once more with the parent's id plus `assignee: \"me\"`"),
        "Linear's half of the comparison is not something anyone can run: {fetch}"
    );

    // And it has to reach the hub. The machine-readable row is the only channel.
    let brief = section(
        find("adj-hub").unwrap().raw_content,
        "## Appendix — Brief for the parent task collection agent",
    );
    let brief_flowed: String = flow(&brief);
    assert!(
        brief_flowed.contains("{assignee or -}"),
        "the collected assignee is dropped before the hub sees it: {brief}"
    );
}

/// A subtask the tracker calls finished has to reach "done", in the tracker's own words.
///
/// "Closed subtasks" is GitHub's vocabulary: Jira has `statusCategory` and Linear has
/// completed states, and neither was named. The parent collection deliberately applies no
/// state filter — unlike the repository-wide Jira query, which drops `Done` server-side —
/// so a finished subtask arrived, failed the done test, failed in progress as well, and was
/// numbered as work to pick up. The row is the only channel, so the terminal state has to
/// be fetched, put in `{status}`, and read there.
#[test]
fn a_subtask_the_tracker_calls_finished_is_not_offered_again() {
    let raw = find("adj-hub").unwrap().raw_content;
    let startup = step(raw, "### Read at startup");
    let flowed: String = flow(&startup);
    assert!(
        flowed.contains("**subtasks the tracker says are finished**"),
        "\"done\" is still defined in one tracker's vocabulary: {startup}"
    );
    assert!(
        flowed.contains("for the `github` family the issue's `state` is `closed`"),
        "no terminal state for the GitHub types: {startup}"
    );
    // The other half of the same rule. The done bucket is read tracker by tracker, and
    // the in-progress one stopped at the board — which only `github-project` has, so a
    // Jira or Linear subtask being worked on somewhere else lands under "next" and gets
    // a number against it. The repository-wide route makes the same comparison already.
    assert!(
        flowed.contains(
            "For `jira`, a state matching `inProgressStatus`, and for `linear` one matching `inProgressState`, is in progress too"
        ),
        "in progress stops at the board, so Jira and Linear are read as untouched: {startup}"
    );
    assert!(
        flowed.contains("for `jira` the `statusCategory` is `Done`"),
        "no terminal state for Jira: {startup}"
    );
    assert!(
        flowed.contains("for `linear` a state treated as completed or cancelled"),
        "no terminal state for Linear: {startup}"
    );
    // Jira is the one place this file bans `statusCategory`, for the in-progress test.
    // Saying so here is what keeps a reader from applying that ban to this line too.
    assert!(
        flowed.contains("**not judging in-progress by `statusCategory`** is another matter"),
        "the Jira terminal test reads as breaking this file's own ban: {startup}"
    );
    // Why the filtering is not done in the query instead: the hub shows what is done.
    assert!(
        flowed.contains("**The parent collection does not filter by state**"),
        "nothing says why the finished children arrive at all: {startup}"
    );

    // The column they arrive in. No twelfth column — the row's shape is pinned
    // elsewhere — so `{status}` carries it, and terminal beats the label.
    let brief = section(
        raw,
        "## Appendix — Brief for the parent task collection agent",
    );
    let brief_flowed: String = flow(&brief);
    assert!(
        brief_flowed.contains("For a finished subtask, put that finished category in `{status}`"),
        "the terminal state is fetched and then dropped before the hub sees it: {brief}"
    );
    assert!(
        brief_flowed.contains("**This takes precedence** over labels or board column names"),
        "the label rule and the terminal rule both claim `{{status}}`: {brief}"
    );

    // And it has to be in what the fetch asks for, per tracker, or there is nothing to
    // put in the column. A column nobody is told the purpose of is one the next edit
    // deletes, which is how this file already argues for the labels and the assignees.
    let fetch = step(raw, "### Fetching what sits under the parent");
    let fetch_flowed: String = flow(&fetch);
    assert!(
        fetch_flowed.contains("`state` is itself the test for \"done\""),
        "nothing says what the sub-issue `state` column is for: {fetch}"
    );
    assert!(
        fetch_flowed.contains(
            "**The `statusCategory` that comes inside `status` is the test for \"done\"**"
        ),
        "the Jira fetch keeps only the status name, which is localized prose: {fetch}"
    );
    assert!(
        fetch_flowed.contains("**Do not drop the state either**"),
        "the Linear fetch drops the field its terminal test reads: {fetch}"
    );
}

/// Two boards under one entry is a configuration that ships, so it has to stand a hub up.
///
/// "If it matches several sources, do not pick one" read as counting `taskSources` elements
/// declines exactly the shape `config.example.json` demonstrates — one repository drawing
/// from two Project v2 boards — and that repository could then never have a parent hub at
/// all. `issueKeys` is a property of the entry, so the reverse lookup answers with an
/// entry; which board to address inside it is the separate question, and "1. Pick the task"
/// already answers the same question for statuses.
#[test]
fn an_entry_with_two_boards_still_stands_a_parent_hub_up() {
    let raw = find("adj-hub").unwrap().raw_content;
    let scoped = section(raw, "## A hub for a parent task");
    let flowed: String = flow(&scoped);
    assert!(
        flowed.contains("**What is counted here is *entries*, not elements of `taskSources`.**"),
        "\"several sources\" is left to be read as counting task sources: {scoped}"
    );
    assert!(
        flowed
            .contains("One entry holding two `github-project` sources is not \"matched several\""),
        "an entry with two boards is still declined as ambiguous: {scoped}"
    );
    assert!(
        flowed.contains("use the one that has `projectFields`"),
        "nothing says which of the two boards to address: {scoped}"
    );
    // Not a new rule: the selection step decides where a status comes from the same way,
    // and two answers to one question is how the two steps start disagreeing.
    assert!(
        flowed
            .contains("the Dedupe in §pick-task decides where status comes from by the same rule"),
        "the board choice is invented rather than taken from the existing precedent: {scoped}"
    );
    // The chosen source is not only where the board query runs: two later steps say
    // "the selected task's own source" and the row carries no source column.
    assert!(
        flowed.contains("§claim and §worktree call"),
        "the later steps are left with no source to call the task's own: {scoped}"
    );
    // And the rule needs the same escape hatch as the ambiguous lookup above it, or a
    // board picked at random moves the wrong card. It has to be an *else*, not a second
    // enumerated case: the rule above answers for two boards and the entry that matched
    // a `github` source and a `github-project` one — whose fetches differ — falls through
    // both, and a rule with a hole in it is read as licence to pick.
    assert!(
        flowed.contains("**Otherwise, do not decide.**"),
        "a board choice with no answer resolves itself silently: {scoped}"
    );
    assert!(
        flowed.contains("sources of different `type`s matched (including a mix of `github` and `github-project`)"),
        "sources of different types under one entry have no answer: {scoped}"
    );
    // The collector must not decide a second time.
    let fetch = step(raw, "### Fetching what sits under the parent");
    let fetch_flowed: String = flow(&fetch);
    assert!(
        fetch_flowed.contains("The board it runs against is **the one the hub handed over**"),
        "the collector picks a board of its own: {fetch}"
    );

    // The premise: this is a shape the repository ships, not a hypothetical.
    let example = include_str!("../../../../config.example.json");
    assert!(
        example.matches("\"type\": \"github-project\"").count() >= 2,
        "the shipped example no longer has an entry with two boards, so the rule above \
         is about nothing"
    );
}
