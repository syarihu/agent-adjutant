//! `adj watch` — the per-repository watch: its settings, what the checks said of each issue, and
//! the hub's decisions. The hub is the caller: it makes a query from the condition, judges the
//! candidates a fetch lists and decides; a poll job runs `fetch` and `advance`.

use serde_json::json;

use super::args::{
    WatchAddArgs, WatchCandidatesArgs, WatchConfirmArgs, WatchDecideArgs, WatchEditArgs,
    WatchListArgs, WatchProposeQueryArgs, WatchRepoArgs, WatchSetQueryArgs,
};
use crate::board::watch_actions::{Changed, add_watch, edit_watch};
use crate::board::watch_signal::Signal;
use crate::registry::Context;
use crate::watch::{
    self, AdvanceOutcome, Decision, EditRequest, FetchOutcome, Move, RemoveOutcome, Verdict, Watch,
};

fn context_of(repo: &Option<String>, hub: &Option<String>) -> Result<Context, String> {
    crate::registry::context(repo.as_deref(), hub.as_deref())
}

fn print_json(value: &impl serde::Serialize) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|e| format!("cannot serialize the answer: {e}"))?;
    println!("{text}");
    Ok(())
}

fn state_of(watch: &Watch) -> &'static str {
    watch.state().as_str()
}

/// What a command that changed a watch answers.
fn changed(watch: &Watch, json: bool) -> Result<(), String> {
    if json {
        return print_json(watch);
    }
    println!(
        "{} — {} (generation {})",
        watch.repo,
        state_of(watch),
        watch.generation
    );
    println!("condition: {}", watch.condition);
    println!("cleanup after draft: {}", watch.cleanup_after_draft);
    if let Some(query) = &watch.query {
        println!("query: {query}");
    }
    if let Some(query) = &watch.proposed_query {
        println!("proposed query (not confirmed): {query}");
    }
    Ok(())
}

/// What `add` and a condition `edit` answer: the watch as `changed` says it, and whether the hub was asked
/// to make a query for it (the same board operation the page's buttons use, so a watch made here gets a
/// query too). `--json` keeps the watch's own keys and adds `asked` and `askError` beside them.
fn changed_and_asked(done: &Changed, json: bool) -> Result<(), String> {
    if json {
        let mut value = serde_json::to_value(&done.watch)
            .map_err(|e| format!("cannot serialize the answer: {e}"))?;
        value["asked"] = json!(done.asked);
        value["askError"] = json!(done.ask_error);
        return print_json(&value);
    }
    changed(&done.watch, false)?;
    match (&done.asked, &done.ask_error) {
        (Some(signal), _) => println!("asked the hub for a query: {}", asked_word(*signal)),
        (None, Some(why)) => eprintln!("could not ask the hub for a query: {why}"),
        (None, None) => {}
    }
    Ok(())
}

fn asked_word(signal: Signal) -> &'static str {
    match signal {
        Signal::Posted => "message left in its inbox",
        Signal::AlreadyAsked => "an earlier ask is still unread",
        Signal::Nothing => "nothing to ask",
    }
}

pub fn add(args: &WatchAddArgs) -> Result<(), String> {
    let ctx = context_of(&args.repo, &args.hub)?;
    let condition = super::dash_is_stdin(&args.condition)?;
    let added = add_watch(
        &ctx,
        &args.watched,
        &condition,
        args.write_access_check,
        args.cleanup_after_draft,
    )?;
    changed_and_asked(&added, args.json)
}

pub fn edit(args: &WatchEditArgs) -> Result<(), String> {
    let ctx = context_of(&args.repo, &args.hub)?;
    let request = EditRequest {
        condition: args
            .condition
            .as_deref()
            .map(super::dash_is_stdin)
            .transpose()?,
        write_access_check: args.write_access_check,
        cleanup_after_draft: args.cleanup_after_draft,
    };
    changed_and_asked(&edit_watch(&ctx, &args.watched, &request)?, args.json)
}

pub fn set_query(args: &WatchSetQueryArgs) -> Result<(), String> {
    let ctx = context_of(&args.repo, &args.hub)?;
    let query = super::dash_is_stdin(&args.query)?;
    changed(&watch::set_query(&ctx, &args.watched, &query)?, args.json)
}

pub fn propose_query(args: &WatchProposeQueryArgs) -> Result<(), String> {
    let ctx = context_of(&args.repo, &args.hub)?;
    let query = super::dash_is_stdin(&args.query)?;
    changed(
        &watch::propose_query(&ctx, &args.watched, &query, args.generation)?,
        args.json,
    )
}

pub fn confirm(args: &WatchConfirmArgs) -> Result<(), String> {
    let ctx = context_of(&args.repo, &args.hub)?;
    let query = super::dash_is_stdin(&args.query)?;
    changed(
        &watch::confirm(&ctx, &args.watched, &query, args.generation, args.start)?,
        args.json,
    )
}

pub fn candidates(args: &WatchCandidatesArgs) -> Result<(), String> {
    let ctx = context_of(&args.repo, &args.hub)?;
    let found = watch::candidates(
        &ctx.state,
        &ctx.repo.slug,
        &args.watched,
        args.limit.unwrap_or(watch::DEFAULT_CANDIDATES),
    )?;
    if args.json {
        return print_json(&found);
    }
    println!(
        "{} candidates ({} shown)",
        found.total,
        found.candidates.len()
    );
    for candidate in &found.candidates {
        println!(
            "#{} {} (updatedAt {}, generation {})",
            candidate.number, candidate.issue.title, candidate.updated_at, candidate.generation
        );
    }
    Ok(())
}

pub fn start(args: &WatchRepoArgs) -> Result<(), String> {
    let ctx = context_of(&args.repo, &args.hub)?;
    changed(&watch::start(&ctx, &args.watched)?, args.json)
}

pub fn stop(args: &WatchRepoArgs) -> Result<(), String> {
    let ctx = context_of(&args.repo, &args.hub)?;
    changed(&watch::stop(&ctx, &args.watched)?, args.json)
}

pub fn remove(args: &WatchRepoArgs) -> Result<(), String> {
    let ctx = context_of(&args.repo, &args.hub)?;
    let outcome = watch::remove(&ctx, &args.watched)?;
    if args.json {
        print_json(&outcome)?;
    }
    let removed = match outcome {
        RemoveOutcome::Removed(removed) => removed,
        // An error, so a script that removes and then adds again notices that nothing was deleted.
        RemoveOutcome::Busy { stopped } => {
            let stopped = if stopped { "It was stopped. " } else { "" };
            return Err(format!(
                "{} was not removed: a fetch or advance of it is still running. {stopped}Try again shortly.",
                args.watched
            ));
        }
    };
    if args.json {
        return Ok(());
    }
    println!(
        "{} removed (stopped, and its records deleted)",
        removed.repo
    );
    for task in &removed.open_tasks {
        match task.number {
            Some(n) => println!("task {} (#{n}) is open and was left as it is", task.task_id),
            None => println!("task {} is open and was left as it is", task.task_id),
        }
    }
    for n in &removed.claimed_not_started {
        println!(
            "#{n} was claimed and no task was started: the issue may stay assigned to you on GitHub (or carry an older version's claim comment), and a watch added again skips an issue that has an assignee or such a comment"
        );
    }
    if removed.unreadable_records > 0 {
        println!(
            "{} issue record(s) could not be read, so which of them were claimed is not known",
            removed.unreadable_records
        );
    }
    Ok(())
}

pub fn list(args: &WatchListArgs) -> Result<(), String> {
    let ctx = context_of(&args.repo, &args.hub)?;
    if args.json {
        return print_json(&watch::list_all(&ctx.state, &ctx.repo.slug)?);
    }
    // The plain list says only what the watches' own records say: nothing a poll record holds.
    let watches = watch::list(&ctx.state, &ctx.repo.slug)?;
    if watches.is_empty() {
        println!("No watches.");
    }
    for watch in &watches {
        println!("{} — {}", watch.repo, watch.state().as_str());
    }
    Ok(())
}

pub fn show(args: &WatchRepoArgs) -> Result<(), String> {
    let ctx = context_of(&args.repo, &args.hub)?;
    let shown = watch::show(&ctx.state, &ctx.repo.slug, &args.watched)?;
    if args.json {
        return print_json(&shown);
    }
    changed(&shown.watch, false)?;
    for issue in &shown.issues {
        let check = serde_json::to_value(&issue.check).unwrap_or_default();
        let decision = serde_json::to_value(&issue.decision).unwrap_or_default();
        println!(
            "#{} check {} decision {}",
            issue.number, check["state"], decision["state"]
        );
    }
    Ok(())
}

pub fn fetch(args: &WatchRepoArgs) -> Result<(), String> {
    let ctx = context_of(&args.repo, &args.hub)?;
    let fetched = match watch::fetch(&ctx, &args.watched)? {
        FetchOutcome::Ran(fetched) => fetched,
        FetchOutcome::Busy => {
            if args.json {
                return print_json(&json!({ "state": "busy" }));
            }
            println!("Another fetch of this watch is running; nothing was done.");
            return Ok(());
        }
    };
    if args.json {
        return print_json(&fetched);
    }
    println!(
        "{}: found {} ({}), unchanged {}, judged {} (passed {}, failed {}), deferred {}, dropped {}",
        fetched.repo,
        fetched.found,
        fetched.visibility,
        fetched.unchanged,
        fetched.judged,
        fetched.passed,
        fetched.failed,
        fetched.deferred,
        fetched.dropped
    );
    if fetched.truncated {
        println!("GitHub cut the search short: there are more issues than were read.");
    }
    for candidate in &fetched.candidates {
        println!(
            "#{} {} (updatedAt {}, generation {})",
            candidate.number, candidate.issue.title, candidate.updated_at, candidate.generation
        );
    }
    Ok(())
}

pub fn decide(args: &WatchDecideArgs) -> Result<(), String> {
    let ctx = context_of(&args.repo, &args.hub)?;
    let verdict = match &args.skip {
        Some(reason) => Verdict::Skip {
            reason: super::dash_is_stdin(reason)?,
        },
        None => Verdict::Take,
    };
    let decided = watch::decide(
        &ctx,
        &args.watched,
        args.number,
        &args.updated_at,
        args.generation,
        &verdict,
    )?;
    if args.json {
        let advance = match &decided.advance {
            Ok(outcome) => json!(outcome),
            Err(error) => json!({ "state": "failed", "error": error }),
        };
        return print_json(&json!({
            "number": decided.number,
            "decision": decided.decision,
            "advance": advance,
        }));
    }
    match &decided.decision {
        Decision::Skip { reason, .. } => println!("#{} skipped: {reason}", decided.number),
        _ => println!("#{} taken", decided.number),
    }
    match &decided.advance {
        Ok(outcome) => say_advance(outcome),
        Err(error) => eprintln!("could not start what was taken: {error}"),
    }
    Ok(())
}

pub fn advance(args: &WatchRepoArgs) -> Result<(), String> {
    let ctx = context_of(&args.repo, &args.hub)?;
    let outcome = watch::advance(&ctx, &args.watched)?;
    if args.json {
        return print_json(&outcome);
    }
    say_advance(&outcome);
    Ok(())
}

fn say_advance(outcome: &AdvanceOutcome) {
    let advanced = match outcome {
        AdvanceOutcome::Busy => {
            println!("Another advance of this watch is running; nothing was done.");
            return;
        }
        AdvanceOutcome::Ran(advanced) => advanced,
    };
    if advanced.moves.is_empty() {
        println!("Nothing was waiting to be started.");
    }
    for moved in &advanced.moves {
        let n = moved.number;
        match &moved.what {
            Move::Started {
                task_id, warnings, ..
            } => {
                println!("#{n} started as task {task_id}");
                for warning in warnings {
                    eprintln!("#{n}: {warning}");
                }
            }
            Move::Lost { reason } => println!("#{n} not started: {reason}"),
            Move::Reset { why } => println!("#{n} must be judged again: {why}"),
            Move::Waiting => println!("#{n} waits for a free place (the limits are reached)"),
            Move::Failed { error } => eprintln!("#{n} not started yet: {error}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::args::{Cli, Commands, WatchAction};
    use clap::Parser;

    #[test]
    fn decide_wants_a_take_or_a_skip_and_not_both() {
        let base = [
            "adj",
            "watch",
            "decide",
            "acme/widget",
            "--number",
            "7",
            "--updated-at",
            "t",
            "--generation",
            "1",
        ];
        let parse = |extra: &[&str]| Cli::try_parse_from(base.iter().chain(extra.iter()));
        assert!(parse(&[]).is_err());
        assert!(parse(&["--take", "--skip", "no"]).is_err());
        let Commands::Watch {
            action: WatchAction::Decide(args),
        } = parse(&["--take"]).unwrap().command
        else {
            panic!("not a decide")
        };
        assert!(args.take && args.number == 7);
        assert!(parse(&["--skip", "no"]).is_ok());
    }

    #[test]
    fn the_verbs_parse() {
        for line in [
            "adj watch add acme/widget --condition x",
            "adj watch add acme/widget --condition x --cleanup-after-draft true",
            "adj watch edit acme/widget --cleanup-after-draft false",
            "adj watch edit acme/widget --write-access-check false",
            "adj watch set-query acme/widget --query label:bug",
            "adj watch propose-query acme/widget --generation 2 --query label:bug",
            "adj watch confirm acme/widget --query label:bug --generation 2 --start",
            "adj watch candidates acme/widget --limit 5 --json",
            "adj watch start acme/widget",
            "adj watch stop acme/widget --json",
            "adj watch remove acme/widget --json",
            "adj watch list",
            "adj watch show acme/widget",
            "adj watch fetch acme/widget",
            "adj watch advance acme/widget --repo acme/widget",
        ] {
            assert!(Cli::try_parse_from(line.split(' ')).is_ok(), "{line}");
        }
    }
}
