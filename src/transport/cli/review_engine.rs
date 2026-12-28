//! `adj review-engine` — which engine reads the diff in this self-review round.
//!
//! Every round used to redo the same reading and arithmetic by hand. This command
//! runs it the same way every time and leaves the procedures.

use serde_json::{Value, json};
use std::path::Path;

use super::args::ReviewEngineArgs;
use crate::infra::agent::Agent;
use crate::infra::env::CODEX_HOME_ENV;
use crate::infra::paths::{codex_home_from, home_dir};
use crate::kernel::agents::{Role, configured_runner, program_of_process};
use crate::kernel::config::{ReviewEngine, ReviewTuning, SelfReview, Settings};
use crate::kernel::prompts::resolve_agent;
use crate::kernel::runner::{agent_from_runner, review_command};
use crate::registry::{Context, ProcessTable};
use crate::task::{
    Engine, NamedPick, NoReviewer, Pick, Reason, Reviewer, ReviewerInForce, Usage, cache_path,
    decide_chosen, decide_for, ledger_usage, missing_program_refusal, named_reviewer,
    newest_codex_limits, read_cache, reviewer_in_force, round_tuning,
};

/// The one line the worker tells the user.
fn message(
    engine: Engine,
    reason: &Reason,
    setting: &str,
    by_command: bool,
    cache: &Path,
    now: i64,
) -> String {
    let cache_disp = cache.display();
    match reason {
        Reason::Pinned if engine == Engine::Agy && !by_command => {
            format!("reviewEngine is {setting}, so agy reviews this round with a fresh sub-agent")
        }
        Reason::Pinned => format!(
            "reviewEngine is {setting}, so {} reviews this round",
            engine.display_name()
        ),
        Reason::OwnAgent => format!(
            "reviewEngine is {setting}, so agy reviews this round with a fresh sub-agent (Claude's usage is not checked)"
        ),
        Reason::Tripped(w) => {
            if let Some(r) = w.resets_at {
                format!(
                    "{} is at {}%, so the review switches to codex (resets in {})",
                    w.name,
                    w.used,
                    super::ago((r - now).max(0))
                )
            } else {
                format!(
                    "{} is at {}%, so the review switches to codex",
                    w.name, w.used
                )
            }
        }
        Reason::CodexMissing(w) => format!(
            "{} is at {}%, but codex is not on PATH, so Claude reviews this round",
            w.name, w.used
        ),
        Reason::CodexTripped { claude, codex } => {
            let resets = codex.resets_at.map_or_else(String::new, |r| {
                format!(" (resets in {})", super::ago((r - now).max(0)))
            });
            format!(
                "{} is at {}%, but codex's {} is at {}% too{resets}, so Claude reviews this round",
                claude.name, claude.used, codex.name, codex.used
            )
        }
        Reason::WithinLimits {
            five_hour,
            seven_day,
        } => {
            let format_pct = |v: Option<f64>| {
                v.map(|f| format!("{}%", f))
                    .unwrap_or_else(|| "unknown".to_string())
            };
            format!(
                "5h at {}, 7d at {}, so Claude reviews this round",
                format_pct(*five_hour),
                format_pct(*seven_day)
            )
        }
        Reason::CacheMissing => format!(
            "The usage check was skipped (no session reported rate limits in the last 15 minutes and {} does not exist), so Claude reviews this round",
            cache_disp
        ),
        Reason::CacheBroken => format!(
            "The usage check was skipped ({} cannot be read as a rate-limit cache), so Claude reviews this round",
            cache_disp
        ),
        Reason::CacheStale { age_secs } => format!(
            "The usage check was skipped ({} is {} old), so Claude reviews this round",
            cache_disp,
            super::ago(*age_secs)
        ),
        Reason::CacheFuture { ahead_secs } => format!(
            "The usage check was skipped ({} is stamped {} in the future), so Claude reviews this round",
            cache_disp,
            super::ago(*ahead_secs)
        ),
        Reason::NoUsage => format!(
            "The usage check was skipped ({} has neither five_hour nor seven_day), so Claude reviews this round",
            cache_disp
        ),
    }
}

/// What the worker passes the reviewer, said after the engine line: the model and reasoning
/// effort this repository set for that engine, and any configured value that was refused (so
/// the reviewer runs on its own default instead, and the person is told why).
fn tuning_note(tuning: &ReviewTuning) -> String {
    let mut parts = Vec::new();
    if let Some(model) = &tuning.model {
        parts.push(format!("model {model}"));
    }
    if let Some(effort) = &tuning.reasoning_effort {
        parts.push(format!("reasoning effort {effort}"));
    }
    let mut note = String::new();
    if !parts.is_empty() {
        note.push_str(&format!(" ({})", parts.join(", ")));
    }
    for line in &tuning.refused {
        note.push_str(&format!("; {line}"));
    }
    note
}

/// What was said of the program the worker runs: what the running worker of this worktree says
/// of itself, else `--agent` (or `ADJUTANT_AGENT`). What was said by the worker comes first,
/// since `--agent` is only the dialect the procedure was rendered in, not the program reading it.
/// The generic procedure, which a codex worker reads, passes none.
fn said_program(ctx: &Context, worktree: Option<&Path>, args: &ReviewEngineArgs) -> Option<String> {
    let recorded = worktree.and_then(|worktree| {
        crate::registry::worker_program(&ctx.state, &ProcessTable::each(), worktree)
    });
    recorded.or_else(|| args.agent.clone()).or_else(|| {
        std::env::var("ADJUTANT_AGENT")
            .ok()
            .filter(|name| Agent::parse(name).is_some())
    })
}

/// The program's own name for what a process or a dialect is called.
fn program_name(said: String) -> String {
    match program_of_process(&said) {
        Some(program) => program.name.to_string(),
        None if said == "claude-code" => "claude".to_string(),
        None => said,
    }
}

/// The program the worker runs, for a worker or a repository with a choice: `said_program`, else
/// the configured runner, which follows what is chosen only while no worker runs.
fn worker_program(
    settings: &Settings,
    ctx: &Context,
    worktree: Option<&Path>,
    args: &ReviewEngineArgs,
) -> Option<String> {
    said_program(ctx, worktree, args)
        .or_else(|| {
            configured_runner(settings, Role::Worker)
                .as_deref()
                .map(agent_from_runner)
        })
        .map(program_name)
}

/// The one line for a round that `roles.selfReview` decided, which names that key.
fn chosen_message(pick: &Pick<'_>, chosen: &str, cache: &Path, now: i64) -> String {
    let engine = [Engine::Claude, Engine::Codex, Engine::Agy]
        .into_iter()
        .find(|engine| engine.as_str() == pick.engine);
    let display = match engine {
        Some(engine) => engine.display_name(),
        None => &pick.engine,
    };
    match &pick.reason {
        Reason::Pinned => format!("roles.selfReview is {chosen}, so {display} reviews this round"),
        Reason::OwnAgent => format!(
            "roles.selfReview is {chosen}, so agy reviews this round with a fresh sub-agent (Claude's usage is not checked)"
        ),
        // The rate-limit reasons come up for claude and codex only.
        reason => format!(
            "roles.selfReview is {chosen}: {}",
            message(
                engine.unwrap_or(Engine::Claude),
                reason,
                chosen,
                pick.command.is_some(),
                cache,
                now
            )
        ),
    }
}

/// The key and value of `selfReview` that decided, as a sentence names it.
fn named_label(named: &NamedPick<'_>) -> String {
    match named.reviewer {
        SelfReview::Skill { name, .. } => format!("selfReview names the skill {name}"),
        SelfReview::Agent { name } => format!("selfReview names the agent {name}"),
    }
}

/// `selfReview` in the answer.
fn named_answer(named: &NamedPick<'_>) -> Value {
    match named.reviewer {
        SelfReview::Skill { name, args } => json!({"skill": name, "args": args}),
        SelfReview::Agent { name } => json!({
            "agent": name,
            "model": named.tuning.model,
            "reasoningEffort": named.tuning.reasoning_effort,
            "refused": named.tuning.refused,
        }),
    }
}

/// `text` followed by each line not already in it.
fn with_lines(mut text: String, lines: &[String]) -> String {
    for line in lines {
        if !text.contains(line.as_str()) {
            text.push_str(&format!("; {line}"));
        }
    }
    text
}

/// No review can be run, and why. A reviewer `selfReview` names can still run, so the answer
/// carries it. `refused` is the `selfReview` values that were not used.
fn refuse(
    args: &ReviewEngineArgs,
    why: String,
    named: Option<&NamedPick<'_>>,
    refused: &[String],
) -> Result<i32, String> {
    let said = match named {
        Some(named) => format!(
            "{}{} for this round. Without it, no review can be run: {why}",
            named_label(named),
            tuning_note(&named.tuning)
        ),
        None => format!("No review can be run: {why}"),
    };
    let said = with_lines(said, refused);
    if !args.json {
        return Err(match named {
            Some(_) => said,
            None => with_lines(why, refused),
        });
    }
    // Said on stdout, where the answer is read: a refusal is not a command that failed, and
    // the worker must not go on as if it had.
    let mut out = json!({
        "engine": null,
        "refusal": why,
        "message": said
    });
    if let Some(named) = named {
        out["selfReview"] = named_answer(named);
    }
    if !refused.is_empty() {
        out["refused"] = json!(refused);
    }
    println!("{}", serde_json::to_string_pretty(&out).unwrap());
    Ok(1)
}

/// `adj review-engine`. The code it exits with is not zero when no review can be run.
pub fn run(args: &ReviewEngineArgs) -> Result<i32, String> {
    let ctx = crate::registry::context_without_hub(args.repo.as_deref())?;
    let worktree = crate::kernel::identity::current_worktree(None).map(std::path::PathBuf::from);
    // From the current config, not the reviewer's: a change reaches a running worker.
    let self_review = &ctx.settings.self_review;
    // The configured runner is a guess, so it does not make a worker known to run Claude.
    // `ADJUTANT_AGENT` is accepted in any case.
    let known_program = || {
        said_program(&ctx, worktree.as_deref(), args)
            .map(|said| program_name(said.trim().to_ascii_lowercase()))
    };
    let named = |program: &dyn Fn() -> Option<String>| {
        named_reviewer(
            self_review.named.as_ref(),
            &ctx.settings.review_tunings,
            program,
        )
    };
    let reviewer = match reviewer_in_force(&ctx.settings, worktree.as_deref()) {
        Ok(reviewer) => reviewer,
        Err(why) => {
            // With the worker's record unreadable, nothing says what it runs.
            let named = match why {
                NoReviewer::WorkerUnknown => named(&|| None),
                NoReviewer::Refused(_) => named(&known_program),
            };
            let why = match why {
                NoReviewer::WorkerUnknown => "the record of the worker running in this worktree \
                    cannot be read, or whether it still runs cannot be told, so which reviewer \
                    it was started with is not known"
                    .to_string(),
                NoReviewer::Refused(why) => why,
            };
            return refuse(args, why, named.as_ref(), &self_review.refused);
        }
    };
    let ReviewerInForce {
        chosen,
        by_roles,
        settings,
    } = reviewer;
    let chosen = chosen.as_deref();
    let named = named(&known_program);
    let setting = &settings.review_engine;
    // With neither role chosen, the answer is made from the config and `--agent` alone.
    let program = by_roles
        .then(|| worker_program(&settings, &ctx, worktree.as_deref(), args))
        .flatten();
    let worker_agent = if by_roles {
        match program.as_deref() {
            Some("agy") => Agent::Agy,
            _ => Agent::Claude,
        }
    } else {
        let runner_agent = configured_runner(&settings, Role::Worker)
            .as_deref()
            .map(agent_from_runner);
        resolve_agent(args.agent.as_deref(), None, runner_agent.as_deref())
    };

    let config_dir = crate::infra::paths::claude_config_dir();
    let cache = cache_path(&config_dir);
    let now = crate::infra::clock::now_secs();
    let (usage, source) = if worker_agent == Agent::Agy {
        (Usage::Missing, "none")
    } else {
        // The ledger first; a ledger that cannot be read is the same as one with nothing to say.
        let root = crate::registry::hook_state_root(std::env::current_dir().ok().as_deref());
        let from_ledger = crate::registry::agent_sessions(&root)
            .ok()
            .and_then(|rows| ledger_usage(&rows, &config_dir, now));
        match from_ledger {
            Some(l) => (Usage::Ledger(l), "ledger"),
            None => (read_cache(&cache), "cache"),
        }
    };
    let codex_on_path = || crate::infra::shell::on_path("codex");
    let codex_usage = || {
        let codex_home =
            codex_home_from(std::env::var(CODEX_HOME_ENV).ok().as_deref(), &home_dir());
        newest_codex_limits(&codex_home, now)
    };
    // `reviewEngine: "agy"` is run by command whoever asks; without a role chosen, the other values
    // name what the worker does itself.
    let pick = if by_roles || matches!(setting, ReviewEngine::Agy) {
        let reviewer = match chosen {
            Some(name) => Reviewer::Chosen(name),
            None => Reviewer::Setting(setting),
        };
        decide_chosen(
            reviewer,
            program.as_deref(),
            &ctx.settings.agents,
            &usage,
            now,
            codex_on_path,
            codex_usage,
        )?
    } else {
        let (engine, reason) = decide_for(
            setting,
            worker_agent,
            &usage,
            now,
            codex_on_path,
            codex_usage,
        )?;
        Pick {
            engine: engine.as_str().to_string(),
            reason,
            command: None,
        }
    };
    if let Some(why) = missing_program_refusal(&pick, || crate::infra::shell::on_path("agy")) {
        return refuse(args, why, named.as_ref(), &self_review.refused);
    }
    let tuning = round_tuning(&pick, &ctx.settings.review_tunings, &ctx.settings.agents);
    let command = pick.command.map(|line| {
        review_command(
            line.template,
            tuning.model.as_deref(),
            tuning.reasoning_effort.as_deref(),
        )
    });
    let said = match chosen {
        Some(chosen) => chosen_message(&pick, chosen, &cache, now),
        None => {
            let engine = match pick.engine.as_str() {
                "codex" => Engine::Codex,
                "agy" => Engine::Agy,
                _ => Engine::Claude,
            };
            message(
                engine,
                &pick.reason,
                setting.as_str(),
                pick.command.is_some(),
                &cache,
                now,
            )
        }
    };
    let text = format!("{said}{}", tuning_note(&tuning));
    let text = match &named {
        Some(named) => {
            // A line the fallback already says is not said twice.
            let note = ReviewTuning {
                refused: named
                    .tuning
                    .refused
                    .iter()
                    .filter(|line| !tuning.refused.contains(line))
                    .cloned()
                    .collect(),
                ..named.tuning.clone()
            };
            format!(
                "{}{} for this round. Without it: {text}",
                named_label(named),
                tuning_note(&note)
            )
        }
        None => text,
    };
    let text = with_lines(text, &self_review.refused);
    let mut refused = tuning.refused.clone();
    refused.extend(self_review.refused.iter().cloned());

    if args.json {
        // The window of Claude's that tripped; codex's, when it tripped too, is told apart.
        let (window, used_percentage, resets_at) = match &pick.reason {
            Reason::Tripped(w)
            | Reason::CodexMissing(w)
            | Reason::CodexTripped { claude: w, .. } => (Some(w.name), Some(w.used), w.resets_at),
            _ => (None, None, None),
        };
        let (codex_window, codex_used_percentage, codex_resets_at) = match &pick.reason {
            Reason::CodexTripped { codex, .. } => {
                (Some(codex.name), Some(codex.used), codex.resets_at)
            }
            _ => (None, None, None),
        };

        let mut out = json!({
            "engine": pick.engine,
            "model": tuning.model,
            "reasoningEffort": tuning.reasoning_effort,
            "refused": refused,
            "setting": chosen.unwrap_or(setting.as_str()),
            "reason": pick.reason.code(),
            "window": window,
            "usedPercentage": used_percentage,
            "resetsAt": resets_at,
            "codexWindow": codex_window,
            "codexUsedPercentage": codex_used_percentage,
            "codexResetsAt": codex_resets_at,
            "source": source,
            "cache": (source != "none").then(|| cache.to_string_lossy().into_owned()),
            "message": text
        });
        if let Some(command) = command {
            out["command"] = json!(command);
        }
        if let Some(named) = &named {
            out["selfReview"] = named_answer(named);
        }
        println!("{}", serde_json::to_string_pretty(&out).unwrap());
    } else {
        println!("{text}");
    }
    Ok(0)
}

#[cfg(test)]
mod tests;
