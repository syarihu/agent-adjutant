//! Starting to watch a repository: the condition is written, nothing is fetched yet.

use super::*;

use crate::registry::Context;

/// How long a condition may be.
const CONDITION_CAP: usize = 4000;

/// The repository as it is keyed, when this hub may watch it: its own, or the `issueRepo` of one
/// of its `github` task sources. A worker works in this hub's checkout, so a task for another
/// repository's issue would be started in the wrong code.
pub(super) fn check_watchable(ctx: &Context, repo: &str) -> Result<String, String> {
    let repo = normalize_repo(repo)?;
    let own = ctx.repo.nwo.to_ascii_lowercase() == repo;
    let source = ctx.settings.task_sources.iter().any(|s| {
        s.get("type").and_then(|t| t.as_str()) == Some("github")
            && s.get("issueRepo")
                .and_then(|r| r.as_str())
                .is_some_and(|r| r.trim().eq_ignore_ascii_case(&repo))
    });
    if !own && !source {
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
    let repo = check_watchable(ctx, repo)?;
    let condition = check_condition(condition)?;
    let now = stamp();
    let watch = Watch {
        repo,
        condition,
        query: None,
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
