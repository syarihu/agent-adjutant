//! `adj review-engine` — which engine reads the diff in this self-review round.
//!
//! Every round used to redo the same reading and arithmetic by hand. This command
//! runs it the same way every time and leaves the procedures.

use serde_json::json;
use std::path::Path;

use super::args::ReviewEngineArgs;
use crate::infra::agent::Agent;
use crate::infra::env::CODEX_HOME_ENV;
use crate::infra::paths::{codex_home_from, home_dir};
use crate::kernel::agents::{Role, configured_runner};
use crate::kernel::config::ReviewTuning;
use crate::kernel::prompts::resolve_agent;
use crate::kernel::runner::agent_from_runner;
use crate::task::{
    Engine, Reason, Usage, cache_path, decide_for, ledger_usage, newest_codex_limits, read_cache,
};

/// The one line the worker tells the user.
fn message(engine: Engine, reason: &Reason, setting: &str, cache: &Path, now: i64) -> String {
    let cache_disp = cache.display();
    match reason {
        Reason::Pinned if engine == Engine::Agy => {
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

/// `adj review-engine`.
pub fn run(args: &ReviewEngineArgs) -> Result<(), String> {
    let ctx = crate::registry::context_without_hub(args.repo.as_deref())?;
    let setting = &ctx.settings.review_engine;
    let runner_agent = configured_runner(&ctx.settings, Role::Worker)
        .as_deref()
        .map(agent_from_runner);
    let worker_agent = resolve_agent(args.agent.as_deref(), None, runner_agent.as_deref());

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
    let (engine, reason) = decide_for(
        setting,
        worker_agent,
        &usage,
        now,
        || crate::infra::shell::on_path("codex"),
        || {
            let codex_home =
                codex_home_from(std::env::var(CODEX_HOME_ENV).ok().as_deref(), &home_dir());
            newest_codex_limits(&codex_home, now)
        },
    )?;
    let empty = ReviewTuning::default();
    let tuning = ctx
        .settings
        .review_tunings
        .for_engine(engine.as_str())
        .unwrap_or(&empty);
    let text = format!(
        "{}{}",
        message(engine, &reason, setting.as_str(), &cache, now),
        tuning_note(tuning)
    );

    if args.json {
        // The window of Claude's that tripped; codex's, when it tripped too, is told apart.
        let (window, used_percentage, resets_at) = match &reason {
            Reason::Tripped(w)
            | Reason::CodexMissing(w)
            | Reason::CodexTripped { claude: w, .. } => (Some(w.name), Some(w.used), w.resets_at),
            _ => (None, None, None),
        };
        let (codex_window, codex_used_percentage, codex_resets_at) = match &reason {
            Reason::CodexTripped { codex, .. } => {
                (Some(codex.name), Some(codex.used), codex.resets_at)
            }
            _ => (None, None, None),
        };

        let out = json!({
            "engine": engine.as_str(),
            "model": tuning.model,
            "reasoningEffort": tuning.reasoning_effort,
            "refused": tuning.refused,
            "setting": setting.as_str(),
            "reason": reason.code(),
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
        println!("{}", serde_json::to_string_pretty(&out).unwrap());
    } else {
        println!("{text}");
    }
    Ok(())
}

#[cfg(test)]
mod tests;
