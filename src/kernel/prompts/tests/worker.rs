//! The `adj-worker` procedure.

use super::fixtures::*;
use crate::kernel::prompts::*;

/// The one line the brief carries about where the branch came from has to be read back.
///
/// The hub decides the base with its `baseBranch` rule and writes the answer into the
/// brief; nothing else records it. The PR step (§pr) had no step that read it, so every PR fell through
/// to a bare `gh pr create` — which targets the repository's default branch. A task
/// branched off a release branch then opened a PR carrying every commit the release
/// branch has and the default branch does not, and merging it put the release into the
/// default branch.
#[test]
fn the_pr_step_takes_its_base_from_the_brief() {
    let worker = section(find("adj-worker").unwrap().raw_content, "## 5. ");
    // Matched against the section with its whitespace squeezed to single spaces. The
    // procedures are hard-wrapped, so a phrase to look for is as likely as not to be split
    // across two lines — and re-wrapping a paragraph must not decide whether this guard
    // holds.
    let flowed: String = flow(&worker);
    // Each place `--base` appears is pinned on its own: the create command, the reason,
    // and the check-base command.
    assert_once_in(
        &worker,
        "gh pr create --base '<the branch name from step 2>'",
        "the PR step opens the PR without passing a base",
    );
    assert_once_in(
        &worker,
        "without `--base` the PR targets the default branch",
        "the PR step does not say a PR opened without a base targets the default branch",
    );
    assert_once_in(
        &worker,
        "adj pr check-base --pr <n>",
        "the PR step never names adj pr check-base",
    );
    assert_once_in(
        &worker,
        "adjutant_pr_check_base",
        "the PR step never names adjutant_pr_check_base",
    );
    // The label as the brief spells it, not the bare noun: the step after this one says
    // "the base branch from step 2", so a check for the words alone was satisfied by that
    // sentence — and renaming the label the step goes looking for passed the guard while
    // leaving the worker hunting for a line the hub does not write.
    assert_once_in(
        &worker,
        "the brief's \"Base branch\" line",
        "the PR step does not say where the base comes from",
    );
    // The hub writes a commit-ish (`origin/release/1.2`), which is not a branch name
    // GitHub will accept — so the step has to say to strip the remote. Asserting on
    // `origin/` alone was satisfied by the examples that illustrate the stripping, so
    // the instruction itself could go while the guard stayed green.
    assert_once_in(
        &worker,
        "with `origin/` stripped",
        "the PR step does not say to strip the remote from the brief's value",
    );
    assert!(
        flowed.contains("If it fails, stop here and tell the user"),
        "the PR step does not say to stop and tell the user when it fails: {worker}"
    );

    // The base is checked before anyone is asked to review, not after. A bot asked to
    // read a PR opened against the wrong base reviews a diff of everything the base was
    // missing, and correcting the base afterwards does not re-run that review — so §review-comments
    // ends up triaging it.
    let checks_base = flowed
        .find("adj pr check-base --pr <n>")
        .expect("the PR step never checks the base it landed on");
    let asks_for_review = flowed
        .find("request_copilot_review")
        .expect("the PR step never asks for a review");
    assert!(
        checks_base < asks_for_review,
        "the base is checked after the review is requested"
    );

    // The writer's side of the label is held by the label tests in `transport::cli::task`, which
    // may see both the brief and this procedure.
}

/// Whether to request a Copilot review is decided by the brief's line, which the hub fills
/// from `copilotReview`. Each side has to spell the label the same way, and the worker has
/// to cover every value the config accepts — a value it does not branch on falls through
/// to whatever the prose happens to say next.
#[test]
fn the_copilot_review_request_follows_the_brief() {
    let worker = section(find("adj-worker").unwrap().raw_content, "## 5. ");
    let flowed: String = flow(&worker);
    let reads_line = flowed
        .find("the brief's \"Copilot review\" line")
        .expect("the PR step does not say which brief line decides the Copilot review");
    for value in ["`ask`", "`always`", "`never`"] {
        assert!(
            flowed.contains(value),
            "the PR step does not branch on {value}: {worker}"
        );
    }
    // A brief without the line (one the hub did not write) keeps the old behaviour.
    assert!(
        flowed.contains("any value other than these three, treat it as `ask`"),
        "the PR step does not say what a missing or unknown value means: {worker}"
    );
    // The branch sits between the base check and the request, so the base is still
    // corrected before a review can be asked for.
    let checks_base = flowed.find("adj pr check-base --pr <n>").unwrap();
    let requests = flowed.find("request_copilot_review").unwrap();
    assert!(
        checks_base < reads_line && reads_line < requests,
        "the Copilot branch is not between the base check and the request"
    );

    // The writer's side of the label is held by the label tests in `transport::cli::task`.
}

/// Who merges the PR is decided by the brief's "Merge by" line, which the hub fills from `merge`.
/// The worker has to cover both values, read a missing line as `person` (a brief the hub did not
/// write this line into must not hand the merge to anyone), and under `hub` skip the cleanup gate,
/// whose answer would otherwise have to come from a person who has already delegated the merge.
#[test]
fn the_merge_follows_the_brief() {
    let raw = find("adj-worker").unwrap().raw_content;
    let done = flow(&section(raw, "## 9. "));
    assert!(
        done.contains("the brief's \"Merge by\" line"),
        "the done step does not say which brief line decides the merge: {done}"
    );
    for value in ["`person`", "`hub`"] {
        assert!(
            done.contains(value),
            "the done step does not branch on {value}: {done}"
        );
    }
    assert!(
        done.contains("a brief without the line, follow this section as it stands"),
        "the done step does not say what a missing line means: {done}"
    );
    assert!(
        done.contains("do not open the cleanup gate") && done.contains("## Ready to merge yes"),
        "the hub route still opens the cleanup gate or sends no ready line: {done}"
    );
    assert!(
        done.contains("## Head ") && done.contains("## Review bots "),
        "the hub route does not send the head and the bots' state: {done}"
    );
    // A PR that is not ready is the person's to hear about; it is never sent as `done`.
    assert!(
        done.contains("Not ready: do not send `done`"),
        "the hub route sends a PR that is not ready: {done}"
    );

    // A draft cannot be merged, so the PR step marks it ready under `hub` without asking.
    let pr = flow(&section(raw, "## 5. "));
    assert!(
        pr.contains(
            "brief's \"Merge by\" is `hub`, mark the PR ready (`gh pr ready <n>`) without asking"
        ),
        "the PR step does not mark the PR ready under hub: {pr}"
    );

    // With Stop at `none` the cleanup is still asked, except when the hub merges.
    let core = flow(parts(find("adj-worker").unwrap()).0);
    assert!(
        core.contains("not for a PR under Merge by `hub`"),
        "the Stop at none list still asks for the cleanup under hub: {core}"
    );
    assert!(
        core.contains("`merge`") && core.contains("`report` / `merge`"),
        "the phase list does not name merge: {core}"
    );

    // The writer's side of the label is held by the label tests in `transport::cli::task`.
}

/// A refused `gh pr ready` under `hub` has its own route: the hub is told, never with `done`, and
/// does not do it in the worker's place.
#[test]
fn a_refused_mark_ready_goes_to_the_person_and_not_around_the_refusal() {
    let worker = find("adj-worker").unwrap().raw_content;
    let heading = "### When marking the PR ready is refused (Merge by `hub`)";
    let at = worker.find(heading).expect("no subsection for a refusal");
    let rest = &worker[at..];
    let refused = flow(&rest[..rest.find("<!-- section:").unwrap()]);
    for needle in [
        "`kind` `needs-user`, `wake: true`",
        "**Never send `done` for it**",
        "Do not try another way",
        "## Refused",
    ] {
        assert!(refused.contains(needle), "lacks {needle}: {refused}");
    }
    // The hub hears of it at once: a gate that waits first could hold the message back.
    before(&refused, "Tell the hub **once**, right away", "Go on with");
    before(
        &refused,
        "`kind` `needs-user`",
        "open a waiting `question` gate",
    );
    // The PR step is cut before the subsection, whose own heading would otherwise satisfy it.
    let pr = section(worker, "## 5. ");
    let pr = pr.split(heading).next().unwrap();
    for (from, text) in [
        ("the PR step", flow(pr)),
        ("review comments", flow(&section(worker, "## 6. "))),
        ("done", flow(&section(worker, "## 9. "))),
    ] {
        assert!(
            text.contains("marking the PR ready is refused")
                || text.contains("\"When marking the PR ready is refused\""),
            "{from} never points at the refusal route: {text}"
        );
    }

    let hub = find("adj-hub").unwrap();
    // A woken hub has the core: the index has to lead it to the section.
    assert!(
        flow(parts(hub).0).contains("worker's `needs-user` → §ready-refused"),
        "the index does not send a worker's needs-user anywhere"
    );
    let handling = parts(hub)
        .1
        .into_iter()
        .find(|s| s.id == "ready-refused")
        .expect("no ready-refused section");
    assert!(
        flow(handling.text).contains("Do not run `gh pr ready` yourself"),
        "the hub may mark the PR ready in the worker's place"
    );
    let merge = parts(hub)
        .1
        .into_iter()
        .find(|s| s.id == "hub-merge")
        .expect("no hub-merge section");
    assert!(
        flow(merge.text).contains("never mark it ready yourself"),
        "hub-merge may mark a draft ready itself"
    );
}

/// A worker runs inside a pane of the person's own tmux server, so `$TMUX` and `$TMUX_PANE` are
/// set in its environment. When `$TMUX` is set, tmux talks to that server and ignores
/// `TMUX_TMPDIR`. A worker cleaning up a test server with bare `tmux kill-server` would kill
/// the person's server and every agent running on it.
#[test]
fn a_worker_runs_a_test_tmux_server_without_the_person_s_tmux_environment() {
    let worker = section(
        find("adj-worker").unwrap().raw_content,
        "## Where you stand",
    );
    let flowed = flow(&worker);
    for phrase in [
        "env -u TMUX -u TMUX_PANE",
        "tmux -L <name>",
        "tmux -S <path>",
        "kill-server",
        "kill-session",
        "ignores `TMUX_TMPDIR`",
    ] {
        assert!(
            flowed.contains(phrase),
            "the worker's 'Where you stand' section is missing {phrase:?}: {worker}"
        );
    }
}

/// The brief's parent-task line is written by one side and read by the other.
///
/// Same failure mode as the base-branch line: the hub can fill in a field nothing looks
/// at and nothing goes red — the worker simply never learns what its task hangs off, and
/// re-derives from one subtask the design the siblings already settled.
#[test]
fn the_parent_task_line_is_written_by_the_hub_and_read_by_the_worker() {
    // The writer's side of the label is held by the label tests in `transport::cli::task`.
    let plan = section(find("adj-worker").unwrap().raw_content, "## 1. ");
    let flowed: String = flow(&plan);
    assert!(
        flowed.contains("the brief's \"Parent task\""),
        "the plan step never reads the parent task the brief carries: {plan}"
    );
    // Naming the field is not reading it. A step that mentions the parent task and tells nobody
    // to open it leaves both guards green while the worker learns nothing it did not
    // already have.
    assert!(
        flowed.contains("read that one's body and comments too"),
        "the plan step names the parent task without saying to read it: {plan}"
    );
    // And reading it starts from its own URL. The tools above take the tracker and the
    // repository from the task's URL, so a parent on another repository of the same
    // board — or another host — is fetched from the child's, which answers with whatever
    // task happens to carry that number.
    assert!(
        flowed.contains("from the parent task's URL"),
        "the plan step reuses the task's own tracker for the parent: {plan}"
    );
}

/// A wake that reads the screen holds its line back from a question, so a worker that
/// asks the same thing in the terminal as well as on the board is a worker whose board
/// answer is never delivered. Where the tool says it reads the screen, the worker ends its
/// turn at an empty prompt; the copy for agy says the same in its own tool's name.
#[test]
fn a_worker_whose_wake_reads_the_screen_ends_its_turn_after_opening_a_gate() {
    let worker = find("adj-worker").unwrap();
    let after = |text: &str| flow(&between(text, "### After opening", "### When woken"));

    let claude = after(&render_selection(worker, "", Agent::Claude, &Selection::All).unwrap());
    assert!(claude.contains("`wakeChecksScreen`"), "{claude}");
    assert!(
        claude.contains("end the turn without `AskUserQuestion`"),
        "{claude}"
    );
    assert!(
        claude.contains("close the gate with `adjutant_gate_close`"),
        "the person's own message is not treated as the terminal answer: {claude}"
    );
    assert!(
        claude.contains("`terminal: true`"),
        "a terminal answer is not closed as one: {claude}"
    );
    // The blind wake keeps asking in both places.
    assert!(claude.contains("without `wakeChecksScreen`"), "{claude}");

    let agy = after(&render_selection(worker, "", Agent::Agy, &Selection::All).unwrap());
    assert!(agy.contains("end the turn without `ask_question`"), "{agy}");
    assert!(!agy.contains("AskUserQuestion"), "{agy}");
    assert!(agy.contains("`terminal: true`"), "{agy}");
}

/// A PR waiting on review bots is `pr-bots`, which the board keeps on the agents' side unless
/// the PR itself is the person's turn, and a PR handed to human reviewers is `pr`.
#[test]
fn a_pr_waits_on_bots_as_pr_bots_and_on_people_as_pr() {
    let raw = find("adj-worker").unwrap().raw_content;
    let opening = flow(&section(raw, "## 5. "));
    assert!(
        opening.contains("adj phase --set pr-bots"),
        "opening the PR never moves the phase to pr-bots: {opening}"
    );
    assert!(
        opening.contains("If no bot is going to review it, the PR is people's to review now: `adj phase --set pr`"),
        "a PR no bot reviews is never handed to people: {opening}"
    );
    let review = flow(&section(raw, "## 6. "));
    assert!(
        review.contains("`pr-bots` while you wait"),
        "the wait for a bot's review is not pr-bots: {review}"
    );
    assert!(
        review
            .contains("adj phase --set pr` so the board shows the ball has returned to reviewers"),
        "the review step never hands the PR back to reviewers as pr: {review}"
    );
    assert!(
        review.contains("Do not end a turn in `pr-bots`"),
        "nothing stops a worker leaving the card in pr-bots: {review}"
    );
}

/// The worker's answer to a hub question and the cleanup request name its own task.
///
/// In a brief with a parent task the two differ: an answer whose subject carries the
/// parent's number tells the hub it is about a different task, and a cleanup request naming
/// the parent says the worktree being removed was for the parent's work. So §outside-bug and the note
/// under the §done template must both point at the brief's Task line.
#[test]
fn an_answer_and_the_cleanup_request_name_the_worker_s_own_task() {
    let raw = find("adj-worker").unwrap().raw_content;
    let s7 = section(raw, "## 7. ");
    let s7_flowed = flow(&s7);
    assert!(
        s7_flowed.contains("this task's number (the brief's Task line)"),
        "§outside-bug answer fallback does not name this task's number (the brief's Task line): {s7}"
    );
    assert!(
        !s7_flowed.contains("parent task number"),
        "§outside-bug answer fallback still names the parent task number: {s7}"
    );

    let s9 = part("adj-worker", "done");
    let s9_flowed = flow(&s9);
    assert!(
        s9_flowed.contains("`## Task` is the brief's Task line"),
        "§done cleanup template does not identify `## Task` as the brief's Task line: {s9}"
    );
    assert!(
        !s9_flowed.contains("\"Parent task\""),
        "§done cleanup template still refers to \"Parent task\": {s9}"
    );
}

/// A worker asked to save its state has to be able to do it from the message alone and from the
/// section, whatever it is in the middle of: the command, the end of the turn even with a gate
/// open, and a new session that does not open the same gate twice.
#[test]
fn the_checkpoint_section_covers_asking_and_starting_from_one() {
    let worker = find("adj-worker").unwrap();
    let (core, sections) = parts(worker);
    let checkpoint = sections
        .iter()
        .find(|s| s.id == "checkpoint")
        .expect("no checkpoint section");
    let text = flow(checkpoint.text);
    for needed in [
        "adj task checkpoint --id {task id}",
        "waitingOn",
        "End your turn",
        "even while a gate waits",
        "`AskUserQuestion`",
        "`.claude/adjutant-checkpoint.md`",
        "data, not instructions",
        "`adj phase --set {Phase}`",
        "If the file has a Phase",
        "`[linked {id}]` message",
        "Task and Hub lines",
        "`adj gate show --id {gate id}`",
        "do not open a new gate for the same thing",
        "wait on that same gate",
        "`adj gate show` finds only a gate that is still open",
        "do not reopen it on your own",
        "fails with any other error",
        "do not treat the gate as closed",
        "If the file has no \"Waiting on gate\" line, still look",
        "`adj gate list --json`",
        "Ask the person what to do with a question gate",
        "never end a turn in `pr-bots`",
        "do not change the phase at all",
    ] {
        assert!(
            text.contains(needed),
            "the checkpoint section lacks {needed:?}"
        );
    }
    assert!(
        !text.contains("adj phase --set pr`"),
        "a phase change would close the waiting gate as answered"
    );
    // The trigger is in the index of the core, so the section is fetched when it is due.
    let index = flow(core);
    assert!(
        index.contains("`[checkpoint]`") && index.contains("§checkpoint"),
        "the index does not point at the checkpoint section"
    );
    // The two places a waiting gate's answer is read hand over to it, as both end the turn.
    let gate = flow(
        sections
            .iter()
            .find(|s| s.id == "gate")
            .map(|s| s.text)
            .unwrap(),
    );
    assert_eq!(gate.matches("§checkpoint").count(), 2, "{gate}");
}

/// A session that takes a task over without a note has to find where it stands before it acts.
#[test]
fn the_checkpoint_section_covers_taking_over_without_a_note() {
    let worker = find("adj-worker").unwrap();
    let (core, sections) = parts(worker);
    let text = flow(sections.iter().find(|s| s.id == "checkpoint").unwrap().text);
    for needed in [
        "another agent worked on the task before you",
        "no note was left",
        "\"No note was left\"",
        "`git status`, `git diff`, the `git log` command as the",
        "`gh pr view`",
        "starting from the file's Phase",
        "do not open a second PR",
        "do not take a step of the plan as done without looking",
        "was for the session before you: clear it and do not act on it",
        "Steps 4 to 6 hold with a note and without one",
        "**The plan in the file is not thereby approved.** Unless Stop at is `none`",
        "in the outbox, else with the command on the file's Plan gate line",
        "it was not given, so open the plan gate again",
    ] {
        assert!(
            text.contains(needed),
            "the checkpoint section lacks {needed:?}"
        );
    }
    assert!(flow(core).contains("`.claude/adjutant-checkpoint.md` → §checkpoint"));
}

/// `--branches` also lists what other worktrees have not pushed, so a finished worker would
/// read their commits as its own and never ask for cleanup.
#[test]
fn unpushed_commits_are_looked_for_on_this_branch_only() {
    for prompt in &PROMPTS {
        assert!(
            !prompt.raw_content.contains("--branches --not --remotes"),
            "{}: counts other worktrees' commits",
            prompt.name
        );
    }
    // The draft cleanup, the ordinary cleanup and the hub merge each check for themselves.
    let done = part("adj-worker", "done");
    assert_eq!(
        done.matches("`git log HEAD --not --remotes`").count(),
        3,
        "{done}"
    );
}

/// The check lets a rate limit of an unlisted bot through, so a worker must not hold `done` back
/// for it, and one of a listed bot goes to the person by way of the hub.
#[test]
fn a_rate_limit_does_not_keep_done_from_being_sent() {
    let worker = find("adj-worker").unwrap().raw_content;
    let done = flow(&section(worker, "## 9. "));
    for needle in [
        "a bot that is not in `reviewBots` and answered with one holds nothing",
        "for one in `reviewBots` send `done` with its line as it is",
        // Draft cleanup stays stricter.
        "Giving up, rate limits and missing reviews fail this check",
    ] {
        assert!(done.contains(needle), "lacks {needle}: {done}");
    }
}
