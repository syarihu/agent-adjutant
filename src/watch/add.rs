//! Starting to watch a repository: the condition is written, nothing is fetched yet.

use super::*;

use crate::registry::Context;
use serde_json::Value;

/// Why a watch of pull requests has no `cleanupAfterDraft`.
pub(super) const NO_CLEANUP: &str = "a watch that receives pull requests opens no draft PR, so there is nothing to clean up after one";

/// Why a watch of pull requests has no `readyWhenDone`.
pub(super) const NO_READY: &str =
    "a watch that receives pull requests opens none of its own, so there is no PR to mark ready";

/// Why a watch of issues has no `startWorker`.
pub(super) const NO_START: &str = "a watch for issues hands them to a worker anyway: starting a worker is a choice of a watch that receives pull requests";

/// How long a condition may be.
const CONDITION_CAP: usize = 4000;

/// The repositories this hub may watch, keyed: its own, the `issueRepo` of each of its `github`
/// task sources, and, when it has a `github-project` source whose board can be told (see
/// `board_qualifier`), the repositories of `issueKeys` with a key: the issues `adj collect` turns
/// into tasks from that board. A worker works in this hub's checkout, so a task for another
/// repository's issue would be started in the wrong code, which is why nothing else is offered.
pub fn watchable_repos(ctx: &Context) -> Vec<String> {
    let mut repos = vec![ctx.repo.nwo.to_ascii_lowercase()];
    for source in &ctx.settings.task_sources {
        if source.get("type").and_then(|t| t.as_str()) != Some("github") {
            continue;
        }
        let Some(repo) = source
            .get("issueRepo")
            .and_then(|r| r.as_str())
            .and_then(|r| normalize_repo(r).ok())
        else {
            continue;
        };
        if !repos.contains(&repo) {
            repos.push(repo);
        }
    }
    if board_qualifier(ctx).is_some() {
        // The rule of `adj collect`: a board issue of a repository with no key is dropped.
        for (repo, key) in &ctx.settings.issue_keys {
            // `adj collect` matches the name as written: one with spaces around it keys nothing.
            if key.as_str().is_none_or(str::is_empty) || repo.trim() != repo {
                continue;
            }
            if let Ok(repo) = normalize_repo(repo)
                && !repos.contains(&repo)
            {
                repos.push(repo);
            }
        }
    }
    repos
}

/// The `project:<owner>/<number>` qualifier of this hub's board, when it can be told: the only
/// `github-project` source, or, of several, the only one with `projectFields` (the one tasks are
/// moved on). GitHub's search ANDs several `project:` qualifiers, so a watch is pinned to exactly one.
fn board_qualifier(ctx: &Context) -> Option<String> {
    let boards: Vec<&Value> = ctx
        .settings
        .task_sources
        .iter()
        .filter(|s| s.get("type").and_then(Value::as_str) == Some("github-project"))
        .collect();
    let board = match boards.as_slice() {
        [only] => *only,
        _ => {
            let mut with_fields = boards
                .iter()
                .filter(|s| s.get("projectFields").is_some_and(Value::is_object));
            match (with_fields.next(), with_fields.next()) {
                (Some(one), None) => *one,
                _ => return None,
            }
        }
    };
    let owner = board.get("projectOwner").and_then(Value::as_str)?;
    let owner_ok = !owner.is_empty()
        && owner.len() <= 39
        && !owner.starts_with('-')
        && owner
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    let number = match board.get("projectNumber")? {
        Value::Number(n) => n.as_u64()?,
        Value::String(s) if s.chars().all(|c| c.is_ascii_digit()) => s.parse().ok()?,
        _ => return None,
    };
    (owner_ok && number > 0).then(|| format!("project:{owner}/{number}"))
}

/// What a fetch adds to the search for `repo`: the board qualifier when `repo` is watchable only
/// through the board, nothing when it is this hub's own or an `issueRepo`. Read from the config on
/// every fetch, so a watch is never stronger than the config of the moment. `Err` when `repo` is
/// not watchable now (the config changed after it was added).
pub(super) fn board_pin(ctx: &Context, repo: &str) -> Result<Option<String>, String> {
    let repo = check_watchable(ctx, repo)?;
    let direct = repo == ctx.repo.nwo.to_ascii_lowercase()
        || ctx.settings.task_sources.iter().any(|source| {
            source.get("type").and_then(Value::as_str) == Some("github")
                && source
                    .get("issueRepo")
                    .and_then(Value::as_str)
                    .and_then(|r| normalize_repo(r).ok())
                    .is_some_and(|r| r == repo)
        });
    if direct {
        return Ok(None);
    }
    board_qualifier(ctx)
        .map(Some)
        .ok_or_else(|| not_watchable(ctx, &repo))
}

fn not_watchable(ctx: &Context, repo: &str) -> String {
    format!(
        "{repo} is not one this hub may watch: it is neither this hub's repository ({}), nor the issueRepo of one of its github task sources, nor an issueKeys repository of its github-project board",
        ctx.repo.nwo
    )
}

/// The repository as it is keyed, when this hub may watch it (see `watchable_repos`).
///
/// A watch of pull requests is for this hub's own repository only: a pull request is taken over
/// into a worktree of this checkout, and one of an issue repository would be of other code.
pub(super) fn check_watchable<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
) -> Result<String, String> {
    let target = target.into();
    let repo = normalize_repo(target.repo)?;
    if target.role == Role::Prs {
        if repo != ctx.repo.nwo.to_ascii_lowercase() {
            return Err(format!(
                "{repo} is not this hub's repository ({}): pull requests are received for it only",
                ctx.repo.nwo
            ));
        }
        return Ok(repo);
    }
    if !watchable_repos(ctx).contains(&repo) {
        return Err(not_watchable(ctx, &repo));
    }
    Ok(repo)
}

/// A condition as it is kept: trimmed, not empty, not huge.
pub(super) fn check_condition(condition: &str) -> Result<String, String> {
    let condition = condition.trim();
    if condition.is_empty() {
        return Err(
            "the condition is empty: say which issues or pull requests the watch is for"
                .to_string(),
        );
    }
    if condition.len() > CONDITION_CAP {
        return Err(format!(
            "the condition is longer than {CONDITION_CAP} bytes"
        ));
    }
    Ok(condition.to_string())
}

/// The settings a watch is added with, beside its condition.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AddSettings {
    pub write_access_check: bool,
    pub cleanup_after_draft: bool,
    pub ready_when_done: bool,
    /// For a watch of pull requests only.
    pub start_worker: bool,
}

/// `add_configured` with the settings most tests give.
#[cfg(test)]
pub fn add<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
    condition: &str,
    write_access_check: bool,
    cleanup_after_draft: bool,
) -> Result<Watch, String> {
    let settings = AddSettings {
        write_access_check,
        cleanup_after_draft,
        ready_when_done: false,
        start_worker: false,
    };
    add_configured(ctx, target, condition, settings)
}

/// Watch `repo` for this hub. It has no query and is not running: the hub makes a query from
/// the condition, the person confirms it, and `start` runs it.
pub fn add_configured<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
    condition: &str,
    settings: AddSettings,
) -> Result<Watch, String> {
    // The hub that picks up the issues is the repository's own: a parent-task hub works on one
    // issue's children, and a watch there would start tasks nobody expects.
    if ctx.repo.hub.is_some() {
        return Err("a watch lives on the repository's own hub".to_string());
    }
    let target = target.into();
    let repo = check_watchable(ctx, target)?;
    if target.role == Role::Prs && settings.cleanup_after_draft {
        return Err(NO_CLEANUP.to_string());
    }
    if target.role == Role::Prs && settings.ready_when_done {
        return Err(NO_READY.to_string());
    }
    if target.role == Role::Issues && settings.start_worker {
        return Err(NO_START.to_string());
    }
    let condition = check_condition(condition)?;
    let now = stamp();
    let watch = Watch {
        repo,
        role: target.role,
        condition,
        query: None,
        proposed_query: None,
        running: false,
        write_access_check: settings.write_access_check,
        cleanup_after_draft: settings.cleanup_after_draft,
        ready_when_done: settings.ready_when_done,
        start_worker: settings.start_worker,
        generation: 1,
        nonce: crate::infra::random::hex(12)?,
        created_at: now.clone(),
        updated_at: now,
        extra: Default::default(),
    };
    // The generation is the store's to answer: a repository that was watched before starts above it.
    store::create_watch(ctx, &watch)
}
