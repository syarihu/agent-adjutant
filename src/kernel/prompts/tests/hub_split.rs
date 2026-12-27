//! Offering a hub for a parent, splitting a task and filing the subtasks.

use super::fixtures::*;
use crate::kernel::prompts::*;

/// Offering a scoped hub is worth doing twice and worth not doing every time.
///
/// The offer costs a tab and an `AskUserQuestion`, so its value is entirely in when it
/// is *not* made: a hub that asks on every issue that happens to have children trains
/// the person to dismiss it, and the two occasions where it helps get dismissed with
/// the rest.
#[test]
fn a_scoped_hub_is_offered_for_a_parent_or_a_split_and_not_otherwise() {
    let offer = step(
        find("adj-hub").unwrap().raw_content,
        "### Offering a hub for a parent task",
    );
    let flowed: String = flow(&offer);
    // Who offers. A hub that is already inside the parent has nobody to offer it to.
    assert!(
        flowed.contains("Only the repository's own hub offers this"),
        "a hub already scoped to a parent offers another one: {offer}"
    );
    assert!(
        flowed.contains("There are only two conditions"),
        "the offer has no closed set of conditions: {offer}"
    );
    assert!(
        flowed.contains("A parent task itself was named"),
        "the offer does not cover being handed the parent itself: {offer}"
    );
    assert!(
        flowed.contains("A task was asked to be broken down"),
        "the offer does not cover being asked to split a task up: {offer}"
    );
    // The one that keeps the offer worth reading.
    assert!(
        flowed.contains("Do not offer it when a subtask is named"),
        "the offer fires on a subtask, where the person has already chosen: {offer}"
    );
    // Approval opens a tab and nothing else — the identifier spelled as the tracker
    // spells it. Not because the address moves with it (`slug_for` folds the identifier
    // before it digests it), but because that string is what the hub that lands there
    // shows, writes into a brief, and matches back against the config.
    assert!(
        flowed.contains("adj hub --tab --hub"),
        "the offer never says how to stand the hub up: {offer}"
    );
    assert!(
        flowed.contains("Pass the key as the tracker spells it"),
        "the offer lets the identifier drift from the key: {offer}"
    );
    // Still the person's trigger. Opening a tab is not dispatching, on either side.
    assert!(
        flowed.contains("The trigger for a dispatch stays with the person"),
        "accepting the offer starts work by itself: {offer}"
    );
}

/// Nothing downstream may wait on a collection that was never sent.
///
/// "When asked to split it" starts from the listing the startup step produced, and said
/// only "wait if it has not come back yet". For a hub whose `startupDashboard` is `false`
/// nothing was ever sent, so that condition is true forever: every "split it" ends the turn
/// with "still being collected", and the next one ends the same way. A hub that cannot be asked to
/// do the one thing it was stood up for is worse than one that collects when it was told
/// not to — the setting was supposed to save a few seconds at startup, not the feature.
///
/// The escape is the file's own, twice over: "If told 'start ALPHA-233' before that has come
/// back, do not wait" in the listing step, and the one-off parent lookup in
/// "Put your own parent task on every dispatch". Both say a person standing there is worth a
/// lookup, and neither is the same rule as keeping startup to one block. This pins the
/// split step to that answer rather than to a third one invented later.
#[test]
fn a_hub_that_was_told_not_to_collect_does_not_wait_for_the_collection_to_split() {
    let split = step(
        find("adj-hub").unwrap().raw_content,
        "### When asked to split it",
    );
    let flowed: String = flow(&split);
    assert!(
        flowed.contains("The collection was never sent"),
        "the split step knows only 'not back yet', not 'never sent': {split}"
    );
    assert!(
        flowed.contains("do not wait. Fetch what is under the parent on the spot"),
        "a hub that never collected is left with nothing to split against: {split}"
    );
    // Naming the consequence, not just the rule. A reader who only has the rule weighs it
    // against "keeping startup to one block" one line below and reaches the wrong answer.
    assert!(
        flowed.contains("Waiting would wait forever"),
        "nothing says what waiting costs here: {split}"
    );
    // And the wait has to arrive already qualified. Flat, it is the whole bug: the reader
    // acts on it before reaching the branch that says it does not apply.
    before(
        &split,
        "Whether that list is at hand splits it three ways",
        "wait for it first",
    );
}

/// Being asked to split a subtask up is being handed a parent.
///
/// "Do not offer it when a subtask is named" and "A task was asked to be broken down" both fit that
/// request, and read as written the exclusion wins — which would have declined to offer
/// exactly where the offer pays for itself, since the split is about to give that issue
/// children. The exclusion is about being told to *start* on a subtask.
#[test]
fn being_asked_to_split_a_subtask_up_still_earns_a_hub() {
    let offer = step(
        find("adj-hub").unwrap().raw_content,
        "### Offering a hub for a parent task",
    );
    let flowed: String = flow(&offer);
    assert!(
        flowed.contains("But offer it when told \"I want to split this subtask\""),
        "the exclusion swallows the request to split a subtask up: {offer}"
    );
    assert!(
        flowed.contains("The exclusion applies when told to **start** that subtask"),
        "the exclusion never says which request it is about: {offer}"
    );
}

/// Splitting a parent is the person's decision, not a shape the hub brings with it.
///
/// A hub that picks a count ("split into 3–5") or an order hands back an answer the person
/// reads as reasoned, and the parent's own body — the only place that says what the work
/// is — is not in the machine row the collector returns, so it has to be fetched here.
/// One approval covers the whole plan: a hub that asks per issue is a hub nobody lets
/// finish. And exactly one side files — the collector is told not to.
#[test]
fn a_split_is_planned_in_one_approval_without_a_shape_the_hub_invented() {
    let raw = find("adj-hub").unwrap().raw_content;
    let split = step(raw, "### When asked to split it");
    let flowed: String = flow(&split);
    // The parent already has children more often than not, and the plan is an addition.
    assert!(
        flowed.contains("do not create the same ones again"),
        "the split can file a second copy of a subtask that already exists: {split}"
    );
    // What to split is in the parent's body, and the collection never carried it.
    assert!(
        flowed.contains("Fetch the parent task's body here"),
        "the plan is drawn from a title and an URL alone: {split}"
    );
    // The two inventions.
    assert!(
        flowed.contains("Do not invent how many pieces"),
        "the hub brings a number of subtasks of its own: {split}"
    );
    assert!(
        flowed.contains("The order they are filed in is not the order to do them in, and no priorities are written"),
        "the filed order is presented as an order to work in: {split}"
    );
    // The exception is narrow: a dependency somebody stated, never one the hub guessed.
    assert!(
        flowed.contains(
            "when the parent's body or the person says one subtask has to be reviewed after another"
        ) && flowed.contains("`--after '{the other subtask's issue url}'`")
            && flowed.contains("Never infer one from overlapping files or a guess"),
        "the hub may write an `--after` it was not told about: {split}"
    );
    assert!(
        flow(raw).contains("**Only a stated dependency is written**"),
        "\"Keeping the structure\" lets the hub write an `--after` it was not told about"
    );
    // One approval, and it is a question rather than a line the person may not answer.
    assert!(
        flowed.contains("Get approval in one go")
            && flowed.contains("Show the whole proposal and open `AskUserQuestion`"),
        "the plan is not put to the person as one approval: {split}"
    );
    assert!(
        flowed.contains("Do not ask N times"),
        "nothing stops an approval being taken per subtask: {split}"
    );

    // A draft that changed is a different draft. "Once" counts the issues, not the
    // times the question is opened — shown-and-filed would let an edit through with an
    // approval that was given to something else.
    assert!(
        flowed.contains("\"One go\" is about the count, not the number of times"),
        "one approval reads as one opening, so an edited draft needs none: {split}"
    );
    assert!(
        flowed.contains("do not go on to filing until approval comes back"),
        "nothing stops an edited draft going straight to the filing step: {split}"
    );
    // The parent leaves this hub the way it leaves it everywhere else in the file. Its
    // identifier alone does not say which repository the issue is in, and an entry can
    // name several.
    assert!(
        flowed.contains("The parent is the parent task's URL the collection returned"),
        "the parent is handed to the issue command as a bare key: {split}"
    );
    assert!(
        flowed.contains("File into the repo the parent issue is in.** That step's default is the report's Found in"),
        "the filing target stops at the source, which is not one repository: {split}"
    );
    // The promise is unconditional and the thing it rests on is not: `parent` takes a
    // subtask-shaped issue, and the filing step falls back to asking when the source
    // names no type. Asked and answered "task", the pieces come out beside the parent.
    assert!(
        flowed.contains("So for `jira` the type is decided here too"),
        "the split promises every piece lands under the parent without pinning the type: {split}"
    );
    // Read twice as "run the duplicate search again, asking per match", which is the
    // one thing the single approval above it is there to prevent.
    assert!(
        flowed.contains("was done while making the proposal"),
        "the duplicate search reads as something this route opens for itself: {split}"
    );
    // Who writes what. The template side belongs to the repository's own command.
    assert!(
        flowed.contains("The hub writes the body, and the filing command holds the template"),
        "the hub and the issue-creation command trade roles: {split}"
    );
    // And the command is fed the approved plan — its other caller feeds it a report.
    assert!(
        flowed.contains("What fills the questionnaire is the approved proposal"),
        "the filing command is left to ask again what was just approved: {split}"
    );
    // The other side of the same rule: the agent that reads the parent files nothing.
    let brief = section(
        raw,
        "## Appendix — Brief for the parent task collection agent",
    );
    let brief_flowed: String = flow(&brief);
    assert!(
        brief_flowed.contains("File subtasks."),
        "both the collector and the hub may now file subtasks: {brief}"
    );
}

/// One of the issues just filed can be started, and only through the step built for that.
///
/// "When handing on to start" reads the collection's row whole — item id, branch, worktree, PR — and an
/// issue created a second ago appears in no collection. Step 4 of "When a request arrives" is the one
/// route that already starts a just-filed issue without a row, so this section hands its one
/// chosen key there instead of growing a second copy of that sourcing. What it cannot inherit
/// is the trigger: that step is entered only by a request spelling out a start, and the person
/// here said "split it", so the yes is taken by a question of its own — once, after all the
/// filing is done, with no key marked as the one to do first. What the row would have carried
/// is fetched for that one key instead of being assumed absent: the hub sits paused while the
/// person decides, and on Jira and Linear assigning replaces, so a check skipped as
/// obviously-empty is how someone else's assignment comes off the issue. The reuse of Step 3
/// is what keeps the sub-issue link out of this section, so Step 3 owns it still.
#[test]
fn a_freshly_filed_subtask_reaches_dispatch_through_the_step_that_needs_no_row() {
    let raw = find("adj-hub").unwrap().raw_content;
    let split = step(raw, "### When asked to split it");
    let flowed: String = flow(&split);
    // Filing ends in a question, not in a line the person may never answer.
    assert!(
        flowed.contains("ask once with `AskUserQuestion` whether to start one"),
        "the split route ends without putting a start to the person: {split}"
    );
    assert!(
        flowed.contains("If told not to start, go back to waiting"),
        "declining the offer leaves the hub holding the question: {split}"
    );
    // The filed order is the order they were filed in, and nothing more.
    assert!(
        flowed.contains("List them in the order filed, with no recommendation"),
        "one of the filed keys is put forward as the one to start: {split}"
    );
    assert!(
        flowed.contains("Options are limited to four, so **at most three keys**"),
        "a split of six offers more options than the question can carry: {split}"
    );
    assert!(
        flowed.contains("Do not extend the list by hand"),
        "the filed subtasks are numbered onto the list on screen: {split}"
    );
    // Where the values come from: the step that already starts an issue with no row.
    assert!(
        flowed.contains("The chosen one is handed to §request-start. Do not copy it here"),
        "this route sources a dispatch of its own instead of reusing Step 4: {split}"
    );
    assert!(
        flowed.contains("The explicit request to start is the answer to this question"),
        "Step 4 is entered without the explicit start it requires: {split}"
    );
    // Why the missing machine row costs nothing here.
    assert!(
        flowed.contains("Fetch that one") && flowed.contains("do the matching of §parent-pick"),
        "the row the collection would have given is neither read nor replaced: {split}"
    );
    assert!(
        flowed.contains("How is exactly §parent-fetch, for one item"),
        "this route writes a second recipe for reading a subtask's state: {split}"
    );
    assert!(
        flowed.contains("Do not go on from Step 4 to Step 5"),
        "the dispatch runs on into a reply addressed to a report that does not exist: {split}"
    );
    assert!(
        flowed.contains("skipping it erases someone else's assignment"),
        "skipping the assignee check reads as free: {split}"
    );
    assert!(
        flowed.contains(
            "If nothing needed filing (the existing ones were enough), do not open the question"
        ),
        "a split that files nothing still opens the question: {split}"
    );
    // Step 4's caller has worker launch settled; here the person is present to be asked.
    assert!(
        flowed.contains("Ask which route"),
        "the worker / worktree question is inherited as skipped: {split}"
    );
    // One tab at a time, and a key named later still has the collection to come back to.
    assert!(
        flowed.contains("Hand over one"),
        "every filed subtask can be dispatched at once: {split}"
    );
    assert!(
        flowed.contains("Do not wait for the collection"),
        "a key named after the question closes is made to wait for a collection: {split}"
    );
    assert!(
        flowed.contains(
            "If the title and URL from filing are no longer at hand, use those of the fetched issue"
        ),
        "a key named a turn later reaches Step 4 with no title to put in the brief: {split}"
    );
    // The menu is where a parent hub asked to split arrives, and 3 runs on to claiming.
    let menu = section(raw, "## When a person talks to you");
    let menu_flowed: String = flow(&menu);
    assert!(
        menu_flowed.contains("go to §parent-split, not 3"),
        "a parent hub asked to split is routed to the step that also claims: {menu}"
    );
    assert!(
        menu_flowed.contains("then asks whether to start one of them"),
        "the menu still describes the split route as one that only files: {menu}"
    );
    // The brief's title has no "1. Pick the task" to come from on either of Step 4's callers.
    let dispatch: String = flow(&step(raw, "### Step 4 — Start it"));
    assert!(
        dispatch.contains("its title is the one used for filing"),
        "the brief's title has no source on a route that skips \"1. Pick the task\": {dispatch}"
    );
    // The shortcut this section takes: filing itself, and the parent link inside it.
    let filing = step(raw, "### Step 3 — File");
    assert!(
        filing.contains("issueCreate.command"),
        "the filing step no longer names the command this route reuses: {filing}"
    );
    let filing_flowed: String = flow(&filing);
    assert!(
        filing_flowed.contains("linking sub-issues"),
        "nothing owns linking the new issue under the parent any more: {filing}"
    );
}

/// Counting a Linear parent's children starts from the key, on both routes that count.
///
/// "Fetching what sits under the parent" already says the hub holds a key and no internal id,
/// and resolves one before listing children. The offer asks the same tracker the same question
/// one step earlier, and was left handed "pass the parent's id" — an id that exists nowhere at that
/// point. It fails as a count of zero, which reads exactly like a task with no children:
/// the offer is then silently never made for any Linear parent.
#[test]
fn the_offer_resolves_a_linear_parent_from_its_key_before_counting() {
    let offer = step(
        find("adj-hub").unwrap().raw_content,
        "### Offering a hub for a parent task",
    );
    let flowed: String = flow(&offer);
    assert!(
        flowed.contains("pass the key to `mcp__linear__get_issue` to get the parent's id"),
        "the offer counts Linear children off an id it was never given: {offer}"
    );
    assert!(
        flowed.contains("the hub holds only the key, not the id"),
        "the offer does not say why the key has to be resolved first: {offer}"
    );
}

/// The structure of a parent's children belongs to the hub, and a dashboard request that adds a
/// child is filed under its parent without the stand-alone-or-sub-issue judgement.
#[test]
fn the_hub_keeps_the_structure_and_files_a_dashboard_child_under_its_parent() {
    let hub = find("adj-hub").unwrap().raw_content;
    let keeping = step(hub, "### Keeping the structure");
    let flowed = flow(&keeping);
    assert!(
        flowed.contains("alone makes, splits, adds and re-parents"),
        "{keeping}"
    );
    assert!(
        flowed.contains("adj task update --id {task_id} --parent '{new url}'"),
        "re-parenting does not say to fix the record: {keeping}"
    );
    assert!(flowed.contains("tracker's first"), "{keeping}");
    // The dashboard route and Step 3 both carry the rule.
    let dashboard = flow(&step(
        hub,
        "### A request from the dashboard (`kind: request`)",
    ));
    assert!(
        dashboard.contains("file the issue as a sub-issue of that parent"),
        "the dashboard route does not file a 子タスクを足す request under its parent"
    );
    let filing = flow(&step(hub, "### Step 3 — File"));
    assert!(
        filing.contains("with no stand-alone-or-sub-issue decision at all"),
        "Step 3 still decides stand-alone or sub-issue for a child added on the board"
    );
    // The base is still not taken from sub-issue links.
    assert!(
        flow(hub).contains("Do not infer them from sub-issue links"),
        "the rule that the base is not inferred from sub-issue links is gone"
    );
}

/// A parent collection that stopped on a failed lookup is not an empty list.
///
/// The collection stops with an error and no rows when the parent, the subtask list or the
/// lookup of who you are fails. The split route uses a fresh collection "as it is" to avoid
/// filing children that already exist; read as a list with no rows, a stopped collection
/// makes every existing child look missing, and the split files them all again.
#[test]
fn a_stopped_parent_collection_is_not_read_as_an_empty_list_when_splitting() {
    let raw = find("adj-hub").unwrap().raw_content;
    let split = step(raw, "### When asked to split it");
    before(
        &split,
        "if it stopped on a failed lookup (an error and no rows",
        "use that list as it is",
    );
    assert!(
        flow(&split).contains("file nothing from it"),
        "the split route may file from a collection that stopped: {split}"
    );
}
