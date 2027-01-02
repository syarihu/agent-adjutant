//! Rules that hold across several procedures, and the always-on instructions.

use super::fixtures::*;
use crate::kernel::prompts::*;

/// Running `tmux kill-server` or `tmux kill-session` against the default server kills the person's
/// server and every agent session on it. Any tmux kill command in a procedure must name an
/// isolated server or strip the person's environment.
#[test]
fn no_procedure_shows_a_tmux_kill_without_naming_the_server() {
    let names = [
        "adj-hub",
        "adj-worker",
        "adj-report",
        "adj-review-hub",
        "adj-reviewer",
    ];
    let mut offenders = Vec::new();
    let mut compliant_in_worker = 0usize;

    for name in names {
        // Every procedure is read: one that `find` no longer knows would otherwise be skipped,
        // and the guard would pass by reading nothing.
        let prompt = find(name).unwrap_or_else(|| panic!("no procedure named {name}"));
        for (i, span) in prompt.raw_content.split('`').enumerate() {
            if i % 2 == 0 {
                continue;
            }
            let trimmed = span.trim();
            let has_tmux = trimmed.contains("tmux");
            let has_kill = trimmed.contains("kill-server") || trimmed.contains("kill-session");
            if !has_tmux || !has_kill {
                continue;
            }
            // The bare subcommand names carry no `tmux`, so prose naming them never reaches
            // here: a span that does is a command line, and a bare `tmux kill-server` is
            // exactly the one that killed the person's server.
            let kill_pos = [trimmed.find("kill-server"), trimmed.find("kill-session")]
                .into_iter()
                .flatten()
                .min()
                .unwrap();
            let before_kill = &trimmed[..kill_pos];
            // Unsetting `$TMUX` alone is not enough: with no `TMUX_TMPDIR` the command still
            // reaches the default socket, which is where the person's server usually lives.
            let compliant = (trimmed.starts_with("env -u TMUX ")
                && before_kill.contains("TMUX_TMPDIR="))
                || before_kill.contains(" -L ")
                || before_kill.contains(" -S ");
            if compliant {
                if name == "adj-worker" {
                    compliant_in_worker += 1;
                }
            } else {
                offenders.push(format!("{name}: `{trimmed}`"));
            }
        }
    }

    assert!(
        offenders.is_empty(),
        "procedures show tmux kill without naming the server: {offenders:#?}"
    );
    assert!(
        compliant_in_worker > 0,
        "adj-worker has no compliant tmux kill example"
    );
}

/// A `gh pr create` with nothing to base it on is the defect itself, not just one
/// wording of it: the flag is easy to drop when the surrounding prose is rewritten.
///
/// The flag has to be inside the command, which is why this reads the command's own span
/// instead of the characters around it. A first version looked within 40 characters of
/// the occurrence and passed a stripped `gh pr create` — the sentence that follows it
/// explains what omitting `--base` does, so the word was there either way, and the guard
/// was reading the explanation rather than the command.
#[test]
fn no_procedure_opens_a_pull_request_without_saying_what_to_base_it_on() {
    let mut found = 0usize;
    for prompt in &PROMPTS {
        for (at, _) in prompt.raw_content.match_indices("gh pr create") {
            found += 1;
            let tail = &prompt.raw_content[at..];
            // The command runs to the end of its backticks, or of its line in a fenced
            // block. Anything past that is prose about the command.
            let end = tail.find(['`', '\n']).unwrap_or(tail.len());
            let command = &tail[..end];
            assert!(
                command.contains("--base"),
                "{} opens a PR with no base: {command}",
                prompt.name
            );
        }
    }
    assert!(
        found > 0,
        "no procedure opens a pull request at all any more"
    );
}

#[test]
fn the_always_on_instructions_carry_the_rule_and_its_reason() {
    // A worker that knows the rule and not the reason weighs it against whatever it was
    // just asked to do, and loses — observed, with the bug fixed in place instead.
    let text = INSTRUCTIONS.to_lowercase();
    assert!(text.contains("not yours to fix"), "{INSTRUCTIONS}");
    assert!(
        text.contains("diff"),
        "the reason is missing: {INSTRUCTIONS}"
    );
    assert!(text.contains("adj skill adj-report"), "{INSTRUCTIONS}");
    assert!(text.contains("adj hub"), "{INSTRUCTIONS}");
}

#[test]
fn the_always_on_instructions_stay_short_enough_to_always_be_on() {
    // The instructions are a short index of when to use which tool (one line per tool an agent
    // should reach for unprompted, #111), so the cap bounds the index rather than forbidding it.
    assert!(
        INSTRUCTIONS.lines().count() <= 11,
        "instructions are {} lines",
        INSTRUCTIONS.lines().count()
    );
    assert!(
        INSTRUCTIONS.contains("adjutant_pr_check_base"),
        "instructions do not name adjutant_pr_check_base: {INSTRUCTIONS}"
    );
    assert!(
        INSTRUCTIONS.contains("adjutant_collect"),
        "instructions do not name adjutant_collect: {INSTRUCTIONS}"
    );
    assert!(
        INSTRUCTIONS.contains("adjutant_worktree"),
        "instructions do not name adjutant_worktree: {INSTRUCTIONS}"
    );
    assert!(
        INSTRUCTIONS.contains("adjutant_emulator") && INSTRUCTIONS.contains("adj emulator"),
        "instructions do not name adj emulator: {INSTRUCTIONS}"
    );
    assert!(
        INSTRUCTIONS.contains("adj worktree"),
        "instructions do not name adj worktree: {INSTRUCTIONS}"
    );
}

#[test]
fn draft_cleanup_requires_the_hubs_own_checks() {
    let worker = flow(&section(find("adj-worker").unwrap().raw_content, "## 9. "));
    for rule in [
        "Cleanup after draft: enabled",
        "no open `must`",
        "git status --short",
        "Do not retry automatically",
        "## Draft cleanup",
        "kind `draft-cleanup` instead of `done`",
    ] {
        assert!(worker.contains(rule), "{rule}");
    }
    let hub = parts(find("adj-hub").unwrap())
        .1
        .into_iter()
        .find(|s| s.id == "cleanup-one")
        .unwrap();
    let cleanup = flow(hub.text);
    // The record, the opt-in, the PR being a draft and its head are `adj pr merge-check`'s rows
    // (`task::check_merge`: `a_draft_without_the_opt_in_is_kept`, `no_or_two_pr_records_are_a_persons`,
    // `a_draft_is_a_persons`, `a_head_that_differs_anywhere_is_a_persons`).
    for rule in [
        "adj pr merge-check",
        "`draft-clear`",
        "equal to the check's `head`",
        "successful verify commands matching the brief",
        "pickedUp.cleanupAfterDraft",
        "adj gate show --id",
        "adj gate list --json --strict",
        "--draft-task",
        ".claude/adjutant-outbox.md",
        "until seen merged",
    ] {
        assert!(cleanup.contains(rule), "{rule}");
    }
}

/// A picked-up PR is marked ready in one place of the procedure; every other route that reaches it
/// points there.
#[test]
fn a_picked_up_pr_is_marked_ready_only_under_the_conditions_of_one_place() {
    let raw = find("adj-worker").unwrap().raw_content;
    let pr = flow(&section(raw, "## 5. "));
    for rule in [
        "Marking a picked-up PR ready (\"Ready when done: enabled\")",
        "Self-review and review comments left no open `must`",
        "Verify passed on that head",
        "CI is done and green on that head",
        "Every bot expected by step 8 was handled or had no findings",
        "convert_to_draft",
        "wait a minute first, whatever the checks say",
        "A PR that is ready already",
        "leave it a draft",
        "With both, mark the PR ready first",
        "always has the \"Issue link\" line's `Resolves",
        "do not pass the issue URL",
    ] {
        assert!(pr.contains(rule), "{rule}");
    }
    let place = "Marking a picked-up PR ready\"";
    for heading in ["## 6. ", "## 9. "] {
        assert!(flow(&section(raw, heading)).contains(place), "{heading}");
    }
    assert!(flow(parts(find("adj-worker").unwrap()).0).contains(place));
    let hub = flow(find("adj-hub").unwrap().raw_content);
    assert!(hub.contains("Ready or draft, you never merge it"));
}

/// `git worktree add` by hand skips the base check and `postCreate` that `adj worktree add` has.
#[test]
fn no_procedure_adds_a_worktree_with_git_itself() {
    for prompt in &PROMPTS {
        assert!(
            !flow(prompt.raw_content).contains("git worktree add -b"),
            "{}: adds a worktree by hand",
            prompt.name
        );
    }
}

/// A prose sweep once lowercased `... on Issue` in a GraphQL query, and the procedures
/// ship inside the binary — so the first anyone would have known is a hub reporting a
/// validation error from a query it was told to run.
#[test]
fn a_type_name_inside_a_fenced_block_keeps_its_case() {
    for prompt in &PROMPTS {
        let mut inside = false;
        for line in prompt.raw_content.lines() {
            if line.trim_start().starts_with("```") {
                inside = !inside;
                continue;
            }
            if !inside {
                continue;
            }
            // GraphQL type conditions and type names are capitalised by definition.
            for word in line.split("... on ").skip(1) {
                let name = word.split_whitespace().next().unwrap_or("");
                assert!(
                    name.starts_with(|c: char| c.is_ascii_uppercase()),
                    "{}: `... on {name}` is not a type name",
                    prompt.name
                );
            }
        }
    }
}
