//! Setting the GitHub search query a watch runs.

use super::*;

use crate::registry::Context;

/// How long a query may be; GitHub reads about 256 characters of one.
const QUERY_CAP: usize = 256;

/// Qualifiers a query may not hold: the fetch pins the repository and the kind itself, and a
/// query that names another repository, owner or kind would widen what the watch reads. These
/// take a value, so anything after them is refused too.
const REFUSED_WITH_VALUE: [&str; 4] = ["repo:", "org:", "user:", "owner:"];

/// The same, as whole words: `is:pr` is refused and `is:private` is not.
const REFUSED_WORDS: [&str; 4] = ["is:pr", "type:pr", "is:pull-request", "type:pull-request"];

/// Whether `bare` is `word` and nothing more of a word: what follows may only be punctuation
/// such as a closing bracket.
fn is_word(bare: &str, word: &str) -> bool {
    bare.strip_prefix(word).is_some_and(|rest| {
        !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':'))
    })
}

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
        let refused = REFUSED_WITH_VALUE
            .iter()
            .find(|q| bare.starts_with(**q))
            .or_else(|| REFUSED_WORDS.iter().find(|q| is_word(&bare, q)));
        if let Some(refused) = refused {
            return Err(format!(
                "the query may not hold `{refused}`: the watch reads open issues of the watched repository only"
            ));
        }
    }
    Ok(query.to_string())
}

/// Put `query` (already checked) in the watch. One that differs from the one set moves the
/// generation on and stops the watch. The proposal is cleared either way: the person has now
/// said what runs. Whether anything changed.
pub(super) fn apply_query(watch: &mut Watch, query: String) -> bool {
    let mut changed = watch.proposed_query.take().is_some();
    if watch.query.as_deref() != Some(query.as_str()) {
        watch.query = Some(query);
        watch.running = false;
        watch.generation += 1;
        changed = true;
    }
    changed
}

/// Set the query. A query that differs from the one set moves the generation on and stops the
/// watch: what it finds is for a person to confirm before it runs.
pub fn set_query(ctx: &Context, repo: &str, query: &str) -> Result<Watch, String> {
    let repo = super::add::check_watchable(ctx, repo)?;
    let query = check_query(query)?;
    store::update_watch(ctx, &repo, |watch| Ok(apply_query(watch, query)))
}
