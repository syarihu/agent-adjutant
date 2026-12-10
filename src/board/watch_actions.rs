//! What a person does to a watch from the page: add one, or change its condition, and have the
//! hub asked to make a query for it.

use serde::Serialize;

use super::watch_signal::{Signal, ask_for_query};
use crate::registry::Context;
use crate::watch::{self, EditRequest, Watch};

/// A watch that was added or edited, and whether the hub was asked to make a query for it. The
/// change stands when the ask failed: `ask_error` says why, and the page offers to ask again.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    pub watch: Watch,
    pub asked: Option<Signal>,
    pub ask_error: Option<String>,
}

fn with_ask(watch: Watch, ask: bool, ctx: &Context) -> Changed {
    if !ask {
        return Changed {
            watch,
            asked: None,
            ask_error: None,
        };
    }
    match ask_for_query(ctx, &watch.repo) {
        Ok(signal) => Changed {
            watch,
            asked: Some(signal),
            ask_error: None,
        },
        Err(e) => Changed {
            watch,
            asked: None,
            ask_error: Some(e),
        },
    }
}

/// Add a watch and ask the hub for its query.
pub fn add_watch(
    ctx: &Context,
    repo: &str,
    condition: &str,
    write_access_check: bool,
) -> Result<Changed, String> {
    let watch = watch::add(ctx, repo, condition, write_access_check)?;
    Ok(with_ask(watch, true, ctx))
}

/// Edit a watch, and ask the hub for a query when the condition changed: the query it has was
/// made from the old one.
pub fn edit_watch(ctx: &Context, repo: &str, request: &EditRequest) -> Result<Changed, String> {
    let key = watch::normalize_repo(repo)?;
    let before = watch::list(&ctx.state, &ctx.repo.slug)?
        .into_iter()
        .find(|w| w.repo == key)
        .map(|w| w.condition);
    let watch = watch::edit(ctx, repo, request)?;
    let condition_changed = before.is_some_and(|before| before != watch.condition);
    Ok(with_ask(watch, condition_changed, ctx))
}
