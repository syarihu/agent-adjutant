//! Setting the GitHub search query a watch runs.

use super::*;

use crate::registry::Context;

/// How long a query may be; GitHub reads about 256 characters of one.
const QUERY_CAP: usize = 256;

/// Qualifiers a query may not hold: the fetch pins the repository and the kind itself, and a
/// query that names another repository, owner or kind would widen what the watch reads.
const REFUSED: [&str; 8] = [
    "repo:",
    "org:",
    "user:",
    "owner:",
    "is:pr",
    "type:pr",
    "is:pull-request",
    "type:pull-request",
];

/// The query as it is kept, or why it is refused. A token is looked at without what may sit in
/// front of a qualifier (a minus for "not", a bracket, a quote), in any case.
pub(super) fn check_query(query: &str) -> Result<String, String> {
    let query = query.trim();
    if query.is_empty() {
        return Err("the query is empty".to_string());
    }
    if query.len() > QUERY_CAP {
        return Err(format!("the query is longer than {QUERY_CAP} bytes"));
    }
    if query.chars().any(char::is_control) {
        return Err("the query holds a control character".to_string());
    }
    for token in query.split_whitespace() {
        let bare = token
            .trim_start_matches(['-', '!', '(', '"', '\'', '`'])
            .to_ascii_lowercase();
        if let Some(refused) = REFUSED.iter().find(|q| bare.starts_with(**q)) {
            return Err(format!(
                "the query may not hold `{refused}`: the watch reads open issues of the watched repository only"
            ));
        }
    }
    Ok(query.to_string())
}

/// Set the query. A query that differs from the one set moves the generation on and stops the
/// watch: what it finds is for a person to confirm before it runs.
pub fn set_query(ctx: &Context, repo: &str, query: &str) -> Result<Watch, String> {
    let repo = super::add::check_watchable(ctx, repo)?;
    let query = check_query(query)?;
    store::update_watch(ctx, &repo, |watch| {
        if watch.query.as_deref() == Some(query.as_str()) {
            return Ok(false);
        }
        watch.query = Some(query);
        watch.running = false;
        watch.generation += 1;
        Ok(true)
    })
}
