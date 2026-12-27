use std::collections::BTreeSet;

use super::wording::wake_note_sentence;
use crate::others::{HUNG_READER_SECS, State};

#[test]
fn a_wake_note_reads_as_a_sentence() {
    assert_eq!(
        wake_note_sentence(
            "the wake was not typed into the session (pid 7): its screen shows a question or a menu"
        ),
        "The wake was not typed into the session (pid 7): its screen shows a question or a menu."
    );
    assert_eq!(wake_note_sentence(""), "");
}

/// What follows `prefix` in the page's `my-work-others.js`, up to `end`.
fn page_constant(prefix: &str, end: &str) -> &'static str {
    let page: &'static str = include_str!("../ui/my-work-others.js");
    let (_, rest) = page
        .split_once(prefix)
        .unwrap_or_else(|| panic!("the page has no `{prefix}`"));
    rest.split_once(end)
        .unwrap_or_else(|| panic!("`{prefix}` is not ended by `{end}`"))
        .0
}

/// Every state, as a chain: a new variant does not compile until it has its place in it.
fn states() -> impl Iterator<Item = State> {
    std::iter::successors(Some(State::Requested), |state| match state {
        State::Requested => Some(State::AiReading),
        State::AiReading => Some(State::AiReady),
        State::AiReady => Some(State::Pushed),
        State::Pushed => Some(State::WaitingOnAuthor),
        State::WaitingOnAuthor => Some(State::Done),
        State::Done => Some(State::Unknown),
        State::Unknown => None,
    })
}

#[test]
fn the_page_copies_the_rules_of_who_is_waiting_and_when_a_reader_has_hung() {
    let secs = page_constant("const OTHERS_HUNG_SECS = ", ";");
    assert_eq!(secs.parse(), Ok(HUNG_READER_SECS));
    let live: BTreeSet<String> = page_constant("const OTHERS_LIVE = [", "]")
        .split(',')
        .map(|name| name.trim().trim_matches('\'').to_string())
        .collect();
    let waiting: BTreeSet<String> = states()
        .filter(|state| state.waits_on_person())
        .map(|state| {
            serde_json::to_value(state)
                .unwrap()
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(live, waiting);
}
