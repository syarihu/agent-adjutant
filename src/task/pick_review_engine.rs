//! Which engine reads the diff in a self-review round, decided from the rate limits of the agent
//! session ledger (`adj hook claude --status-line` fills it) or, failing that, the rate-limit cache.
//! When Claude is short, codex's own windows (read from its rollout) say whether switching to it
//! would only move the problem.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::CodexLimits;
use crate::infra::agent::Agent;
use crate::infra::template::contains_placeholder;
use crate::kernel::agents::{AgentDef, builtin_review_runner};
use crate::kernel::config::{ReviewEngine, ReviewTuning};
use crate::kernel::runner::MODEL_PLACEHOLDER;
use crate::registry::{AgentSession, RateLimits, RateWindow};

/// The 5-hour window trips at or above this.
const FIVE_HOUR_LIMIT: f64 = 50.0;
/// The 7-day window trips above this.
const SEVEN_DAY_LIMIT: f64 = 70.0;
/// A cache older than this says nothing about now.
const STALE_AFTER_SECS: i64 = 15 * 60;
/// The fallback for a user whose status line script writes it on every draw, per account,
/// directly under the config directory.
const CACHE_FILE: &str = "rate-limit-cache.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Claude,
    Agy,
    Codex,
}

impl Engine {
    pub fn as_str(self) -> &'static str {
        match self {
            Engine::Claude => "claude",
            Engine::Agy => "agy",
            Engine::Codex => "codex",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Engine::Claude => "Claude",
            Engine::Agy => "agy",
            Engine::Codex => "codex",
        }
    }
}

/// One window that tripped.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    /// "5h" or "7d"
    pub name: &'static str,
    pub used: f64,
    pub resets_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Reason {
    Pinned,
    /// An agy worker under `auto`: its own sub-agent does not spend Claude's usage windows, so
    /// no rate-limit check is run.
    OwnAgent,
    Tripped(Window),
    CodexMissing(Window),
    /// Claude's window tripped, but so did one of codex's: switching would not help.
    CodexTripped {
        claude: Window,
        codex: Window,
    },
    WithinLimits {
        five_hour: Option<f64>,
        seven_day: Option<f64>,
    },
    CacheMissing,
    CacheBroken,
    CacheStale {
        age_secs: i64,
    },
    /// `captured_at` is later than now: clock skew or a broken cache, so it says nothing about now.
    CacheFuture {
        ahead_secs: i64,
    },
    NoUsage,
}

impl Reason {
    pub fn code(&self) -> &'static str {
        match self {
            Reason::Pinned => "pinned",
            Reason::OwnAgent => "own-agent",
            Reason::Tripped(_) => "tripped",
            Reason::CodexMissing(_) => "codex-missing",
            Reason::CodexTripped { .. } => "codex-tripped",
            Reason::WithinLimits { .. } => "within-limits",
            Reason::CacheMissing => "cache-missing",
            Reason::CacheBroken => "cache-broken",
            Reason::CacheStale { .. } => "cache-stale",
            Reason::CacheFuture { .. } => "cache-future",
            Reason::NoUsage => "no-usage",
        }
    }
}

/// The usage as read, not yet judged.
#[derive(Debug)]
pub enum Usage {
    Missing,
    Broken,
    Read(Value),
    /// A session row of the agent session ledger that is fresh enough to say something.
    Ledger(LedgerUsage),
}

/// The rate limit windows of one ledger row, as `ledger_usage` picked it.
#[derive(Debug, Clone, PartialEq)]
pub struct LedgerUsage {
    pub session_id: String,
    pub last_event_at: i64,
    pub five_hour: Option<RateWindow>,
    pub seven_day: Option<RateWindow>,
}

/// `rate-limit-cache.json` under the Claude config directory (`infra::paths::claude_config_dir`).
pub fn cache_path(claude_config_dir: &Path) -> PathBuf {
    claude_config_dir.join(CACHE_FILE)
}

/// NotFound -> Missing; any other read error, invalid JSON -> Broken; otherwise Read.
pub fn read_cache(path: &Path) -> Usage {
    match std::fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str(&text) {
            Ok(v) => Usage::Read(v),
            Err(_) => Usage::Broken,
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Usage::Missing,
        Err(_) => Usage::Broken,
    }
}

/// The figures of the Claude row under `config_dir` with the newest `lastEventAt` that has at
/// least one window with a `usedPercent`, however old it is (`newest_limits` for `claude`).
pub fn newest_usage(rows: &[AgentSession], config_dir: &Path) -> Option<LedgerUsage> {
    let (row, at, limits) = newest_limits(rows, "claude", config_dir)?;
    Some(LedgerUsage {
        session_id: row.session_id.clone(),
        last_event_at: at,
        five_hour: limits.five_hour.clone(),
        seven_day: limits.seven_day.clone(),
    })
}

/// The row of `agent` under `config_dir` with the newest `lastEventAt` that has at least one
/// window with a `usedPercent`, however old it is, with that time and its windows.
///
/// `lastEventAt` also moves for hooks, so it is when the session was last seen alive, not when
/// the figures were drawn; the figures may be older than the age says. The row is picked by
/// `lastEventAt` here, whatever order `rows` come in; of equal times the first wins.
pub fn newest_limits<'a>(
    rows: &'a [AgentSession],
    agent: &str,
    config_dir: &Path,
) -> Option<(&'a AgentSession, i64, &'a RateLimits)> {
    let mut best: Option<(&AgentSession, i64, &RateLimits)> = None;
    for row in rows {
        let Some(at) = row.last_event_at else {
            continue;
        };
        if row.agent.as_deref() != Some(agent)
            || row.config_dir.as_deref().map(Path::new) != Some(config_dir)
        {
            continue;
        }
        let Some(limits) = &row.rate_limits else {
            continue;
        };
        let has_figure = [
            &limits.five_hour,
            &limits.seven_day,
            &limits.third_party_five_hour,
            &limits.third_party_seven_day,
        ]
        .into_iter()
        .any(|w| w.as_ref().is_some_and(|w| w.used_percent.is_some()));
        if has_figure && best.is_none_or(|(_, newest, _)| at > newest) {
            best = Some((row, at, limits));
        }
    }
    best
}

/// `newest_usage`, if its row is no older than the cache may be.
pub fn ledger_usage(rows: &[AgentSession], config_dir: &Path, now: i64) -> Option<LedgerUsage> {
    let usage = newest_usage(rows, config_dir)?;
    (0..=STALE_AFTER_SECS)
        .contains(&(now - usage.last_event_at))
        .then_some(usage)
}

/// The window that trips, if any: the 5-hour window is judged first, a window that is missing is
/// judged alone.
fn tripped(five: Option<(f64, Option<i64>)>, seven: Option<(f64, Option<i64>)>) -> Option<Window> {
    match (five, seven) {
        (Some((f, resets_at)), _) if f >= FIVE_HOUR_LIMIT => Some(Window {
            name: "5h",
            used: f,
            resets_at,
        }),
        (_, Some((s, resets_at))) if s > SEVEN_DAY_LIMIT => Some(Window {
            name: "7d",
            used: s,
            resets_at,
        }),
        _ => None,
    }
}

/// The window of codex's that trips, by the same rules as Claude's. A window with no reset time,
/// or one that has already passed, is the figure of a period that is over, so it counts for
/// nothing: codex may well have more room than it last said.
fn codex_tripped(limits: &CodexLimits, now: i64) -> Option<Window> {
    let live = |w: &Option<RateWindow>| {
        let w = w.as_ref()?;
        let resets_at = w.resets_at.filter(|at| *at > now)?;
        Some((w.used_percent?, Some(resets_at)))
    };
    tripped(live(&limits.five_hour), live(&limits.seven_day))
}

/// The trip rules, over figures already known to be fresh. The 5-hour window is judged first; a
/// window that is missing is judged alone. `codex_on_path` is only called when a window trips,
/// and `codex_usage` only when it returned true: switching to codex that is as short as Claude
/// is no relief, so Claude stays. Codex whose usage is unknown is taken as having room, as it
/// was before its windows were read.
fn judge(
    five: Option<(f64, Option<i64>)>,
    seven: Option<(f64, Option<i64>)>,
    now: i64,
    codex_on_path: impl FnOnce() -> bool,
    codex_usage: impl FnOnce() -> Option<CodexLimits>,
) -> (Engine, Reason) {
    if five.is_none() && seven.is_none() {
        return (Engine::Claude, Reason::NoUsage);
    }
    match tripped(five, seven) {
        None => (
            Engine::Claude,
            Reason::WithinLimits {
                five_hour: five.map(|(f, _)| f),
                seven_day: seven.map(|(s, _)| s),
            },
        ),
        Some(w) if codex_on_path() => {
            match codex_usage().and_then(|limits| codex_tripped(&limits, now)) {
                Some(codex) => (Engine::Claude, Reason::CodexTripped { claude: w, codex }),
                None => (Engine::Codex, Reason::Tripped(w)),
            }
        }
        Some(w) => (Engine::Claude, Reason::CodexMissing(w)),
    }
}

/// The decision, as a function of its inputs. `codex_on_path` is only called when a window trips,
/// and `codex_usage` only when one has and codex is on PATH.
/// Err only for a `reviewEngine` value that is not auto / claude / codex; the message shows
/// the value as it was configured.
#[cfg(test)]
pub fn decide(
    setting: &ReviewEngine,
    usage: &Usage,
    now: i64,
    codex_on_path: impl FnOnce() -> bool,
    codex_usage: impl FnOnce() -> Option<CodexLimits>,
) -> Result<(Engine, Reason), String> {
    decide_for(
        setting,
        Agent::Claude,
        usage,
        now,
        codex_on_path,
        codex_usage,
    )
}

/// Why no round can be run under this `reviewEngine`, or `None` for a value it takes.
pub fn review_engine_refusal(setting: &ReviewEngine) -> Option<String> {
    match setting {
        ReviewEngine::Other(text) => Some(format!(
            "reviewEngine is {text}; it takes \"auto\", \"claude\" or \"codex\""
        )),
        _ => None,
    }
}

/// Like `decide`, taking the asking worker's agent. For an agy worker, `codex` still pins codex,
/// while `claude` and `auto` both pick agy's own sub-agent without checking Claude's usage windows
/// or calling `codex_on_path` / `codex_usage`.
/// Err only for a `reviewEngine` value that is not auto / claude / codex; the message shows
/// the value as it was configured.
pub fn decide_for(
    setting: &ReviewEngine,
    worker_agent: Agent,
    usage: &Usage,
    now: i64,
    codex_on_path: impl FnOnce() -> bool,
    codex_usage: impl FnOnce() -> Option<CodexLimits>,
) -> Result<(Engine, Reason), String> {
    if let Some(why) = review_engine_refusal(setting) {
        return Err(why);
    }
    if matches!(setting, ReviewEngine::Codex) {
        return Ok((Engine::Codex, Reason::Pinned));
    }
    if worker_agent == Agent::Agy {
        return Ok(match setting {
            ReviewEngine::Claude => (Engine::Agy, Reason::Pinned),
            ReviewEngine::Auto => (Engine::Agy, Reason::OwnAgent),
            ReviewEngine::Codex | ReviewEngine::Other(_) => unreachable!(),
        });
    }
    match setting {
        ReviewEngine::Claude => Ok((Engine::Claude, Reason::Pinned)),
        ReviewEngine::Codex | ReviewEngine::Other(_) => unreachable!(),
        ReviewEngine::Auto => match usage {
            Usage::Missing => Ok((Engine::Claude, Reason::CacheMissing)),
            Usage::Broken => Ok((Engine::Claude, Reason::CacheBroken)),
            // Its age was judged when it was picked.
            Usage::Ledger(l) => {
                let window = |w: &Option<RateWindow>| {
                    w.as_ref()
                        .and_then(|w| w.used_percent.map(|used| (used, w.resets_at)))
                };
                Ok(judge(
                    window(&l.five_hour),
                    window(&l.seven_day),
                    now,
                    codex_on_path,
                    codex_usage,
                ))
            }
            Usage::Read(v) => {
                if !v.is_object() {
                    return Ok((Engine::Claude, Reason::CacheBroken));
                }
                let captured_at = match v.get("captured_at").and_then(|c| c.as_f64()) {
                    Some(c) => c as i64,
                    None => return Ok((Engine::Claude, Reason::CacheBroken)),
                };
                if captured_at > now {
                    return Ok((
                        Engine::Claude,
                        Reason::CacheFuture {
                            ahead_secs: captured_at - now,
                        },
                    ));
                }
                let age = now - captured_at;
                if age > STALE_AFTER_SECS {
                    return Ok((Engine::Claude, Reason::CacheStale { age_secs: age }));
                }

                let window = |key: &str| {
                    let w = v.get(key)?;
                    let used = w.get("used_percentage").and_then(|u| u.as_f64())?;
                    let resets_at = w
                        .get("resets_at")
                        .and_then(|u| u.as_f64())
                        .map(|u| u as i64);
                    Some((used, resets_at))
                };
                Ok(judge(
                    window("five_hour"),
                    window("seven_day"),
                    now,
                    codex_on_path,
                    codex_usage,
                ))
            }
        },
    }
}

/// What says who reviews a round, when `roles` names the worker or the reviewer.
#[derive(Debug, Clone, Copy)]
pub enum Reviewer<'a> {
    /// `roles.selfReview` is silent: `reviewEngine`, as it is read without roles.
    Setting(&'a ReviewEngine),
    /// The value of `roles.selfReview`: `auto`, or the name of an agent.
    Chosen(&'a str),
}

/// A command that does the review.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReviewLine<'a> {
    pub template: &'a str,
    /// Claude Code's built-in line, which also takes the reasoning effort.
    pub built_in: bool,
}

/// Who reviews the round, and by what command. With no command the worker does it the way its
/// procedure says for that engine.
#[derive(Debug, Clone, PartialEq)]
pub struct Pick<'a> {
    /// `claude`, `codex`, `agy`, or the name of an added agent.
    pub engine: String,
    pub reason: Reason,
    pub command: Option<ReviewLine<'a>>,
}

/// The command that does the review of `engine` for a worker running `worker`, where there is
/// one: a `selfReviewRunner` the person wrote, or Claude's built-in line for every worker not
/// known to be Claude, which alone can be told to start the reviewer itself.
pub fn review_line<'a>(
    engine: &str,
    worker: Option<&str>,
    agents: &'a BTreeMap<String, AgentDef>,
) -> Option<ReviewLine<'a>> {
    let template = agents.get(engine)?.self_review_runner.as_deref()?;
    let built_in = builtin_review_runner(engine) == Some(template);
    let needed = worker != Some("claude");
    (!built_in || needed).then_some(ReviewLine { template, built_in })
}

/// What of `tuning` the command `line` really carries: a model only where the command has
/// `{model}`, a reasoning effort only for Claude Code's built-in line. Each value that is set
/// and not carried is said in `refused`, `model_key` naming where the model is written.
pub fn command_tuning(
    engine: &str,
    line: &ReviewLine<'_>,
    model_key: &str,
    mut tuning: ReviewTuning,
) -> ReviewTuning {
    let command = format!("agents.{engine}.selfReviewRunner");
    if !contains_placeholder(line.template, MODEL_PLACEHOLDER)
        && let Some(model) = tuning.model.take()
    {
        tuning.refused.push(format!(
            "{model_key} is {model} but {command} has no {{{MODEL_PLACEHOLDER}}}, so it is not applied"
        ));
    }
    if !line.built_in
        && let Some(effort) = tuning.reasoning_effort.take()
    {
        tuning.refused.push(format!(
            "reviewReasoningEffort.{engine} is {effort} but {command} is a command of your own, \
             which gets no reasoning effort, so it is not applied"
        ));
    }
    tuning
}

/// The command a round by `engine` runs, as far as it is known before there is a round: none
/// unless the worker or the reviewer is named through `roles`, and none for an agy worker
/// under `reviewEngine`, which has a sub-agent of its own review.
pub fn standing_review_line<'a>(
    engine: &str,
    worker: Option<&str>,
    agents: &'a BTreeMap<String, AgentDef>,
    reviewer_chosen: bool,
    worker_chosen: bool,
) -> Option<ReviewLine<'a>> {
    let by_roles = reviewer_chosen || worker_chosen;
    let own_sub_agent = !reviewer_chosen && worker == Some("agy") && engine == "claude";
    (by_roles && !own_sub_agent)
        .then(|| review_line(engine, worker, agents))
        .flatten()
}

/// `decide_for` for a repository whose worker or reviewer is chosen. `worker` is the program the
/// worker runs, `None` when nothing says; `agents` is the registry.
///
/// A `selfReviewRunner` the person wrote is used for its name. Claude's built-in line is used
/// for every worker not known to be Claude, except an agy worker whose own sub-agent reviews:
/// under `auto`, and under `reviewEngine`.
pub fn decide_chosen<'a>(
    reviewer: Reviewer<'_>,
    worker: Option<&str>,
    agents: &'a BTreeMap<String, AgentDef>,
    usage: &Usage,
    now: i64,
    codex_on_path: impl FnOnce() -> bool,
    codex_usage: impl FnOnce() -> Option<CodexLimits>,
) -> Result<Pick<'a>, String> {
    let agy = worker == Some("agy");
    let worker_agent = if agy { Agent::Agy } else { Agent::Claude };
    let decide = |setting: &ReviewEngine| {
        decide_for(
            setting,
            worker_agent,
            usage,
            now,
            codex_on_path,
            codex_usage,
        )
        .map(|(engine, reason)| (engine.as_str().to_string(), reason))
    };
    let (engine, reason) = match reviewer {
        Reviewer::Setting(setting) => decide(setting)?,
        Reviewer::Chosen("auto") => decide(&ReviewEngine::Auto)?,
        Reviewer::Chosen(name) => (name.to_string(), Reason::Pinned),
    };
    let own_sub_agent = agy && engine == "agy" && !matches!(reviewer, Reviewer::Chosen("agy"));
    let command = match own_sub_agent {
        true => None,
        false => review_line(&engine, worker, agents),
    };
    Ok(Pick {
        engine,
        reason,
        command,
    })
}

#[cfg(test)]
mod tests;
// The message tests left in src/transport/cli/review_engine/tests.rs read the same clock.
#[cfg(test)]
pub(crate) use tests::NOW;
