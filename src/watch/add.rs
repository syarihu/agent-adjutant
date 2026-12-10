//! Starting to watch a repository: the condition is written, nothing is fetched yet.

use super::*;

use crate::registry::Context;

/// How long a condition may be.
const CONDITION_CAP: usize = 4000;

/// The repositories this hub may watch, keyed: its own, and the `issueRepo` of each of its
/// `github` task sources. A worker works in this hub's checkout, so a task for another
/// repository's issue would be started in the wrong code.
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
    repos
}

/// The repository as it is keyed, when this hub may watch it (see `watchable_repos`).
pub(super) fn check_watchable(ctx: &Context, repo: &str) -> Result<String, String> {
    let repo = normalize_repo(repo)?;
    if !watchable_repos(ctx).contains(&repo) {
        return Err(format!(
            "{repo} is neither this hub's repository ({}) nor the issueRepo of one of its github task sources",
            ctx.repo.nwo
        ));
    }
    Ok(repo)
}

/// A condition as it is kept: trimmed, not empty, not huge.
pub(super) fn check_condition(condition: &str) -> Result<String, String> {
    let condition = condition.trim();
    if condition.is_empty() {
        return Err("the condition is empty: say which issues may be picked up".to_string());
    }
    if condition.len() > CONDITION_CAP {
        return Err(format!(
            "the condition is longer than {CONDITION_CAP} bytes"
        ));
    }
    Ok(condition.to_string())
}

/// Watch `repo` for this hub. It has no query and is not running: the hub makes a query from
/// the condition, the person confirms it, and `start` runs it.
pub fn add(
    ctx: &Context,
    repo: &str,
    condition: &str,
    write_access_check: bool,
) -> Result<Watch, String> {
    // The hub that picks up the issues is the repository's own: a parent-task hub works on one
    // issue's children, and a watch there would start tasks nobody expects.
    if ctx.repo.hub.is_some() {
        return Err("a watch lives on the repository's own hub".to_string());
    }
    let repo = check_watchable(ctx, repo)?;
    let condition = check_condition(condition)?;
    let now = stamp();
    let watch = Watch {
        repo,
        condition,
        query: None,
        proposed_query: None,
        running: false,
        write_access_check,
        generation: 1,
        nonce: crate::infra::random::hex(12)?,
        created_at: now.clone(),
        updated_at: now,
        extra: Default::default(),
    };
    store::create_watch(ctx, &watch)?;
    Ok(watch)
}
