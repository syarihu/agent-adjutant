//! The page has a word for every value the server sends.

use std::collections::BTreeSet;

use super::fixtures::*;

/// Whether `body` has `name` as a key, `name:` or `'name':`, and not as the end of a longer word.
fn has_key(body: &str, name: &str) -> bool {
    body.contains(&format!("'{name}':"))
        || body.match_indices(&format!("{name}:")).any(|(i, _)| {
            body[..i]
                .chars()
                .last()
                .is_none_or(|c| !(c.is_alphanumeric() || "_-'".contains(c)))
        })
}

fn serde_name(v: impl serde::Serialize) -> String {
    serde_json::to_value(v)
        .unwrap()
        .as_str()
        .unwrap()
        .to_string()
}

/// Every variant of an enum, as an array beside a `match` over the same list with no wildcard
/// arm: a new variant does not compile until it is listed.
macro_rules! every {
    ($ty:ident: $($variant:ident),+ $(,)?) => {{
        let _ = |v: $ty| match v {
            $($ty::$variant => {})+
        };
        [$($ty::$variant),+]
    }};
}

/// Fails with every one of `names` the page's `const {table} = {` has no key for.
#[track_caller]
fn assert_words(table: &str, names: impl IntoIterator<Item = impl AsRef<str>>) {
    let body = page_table(&format!("const {table} = {{"), "};");
    let missing: Vec<String> = names
        .into_iter()
        .filter(|name| !has_key(body, name.as_ref()))
        .map(|name| name.as_ref().to_string())
        .collect();
    assert!(missing.is_empty(), "{table} has no {}", missing.join(", "));
}

// Not checked here:
// - JULES_LABEL, PR_STATES: no server enum matches what is sent.
// - PR_LEVEL: only old records have it.
// - STACK_PR_ICON: the same as PR_STATES.
// - PRD_CAT_TAB, and the session state tables (STATE_LABEL, ROW_LABEL, WORK_GLYPH,
//   WORK_HUB_WORD): the page derives the value itself.
// - PRD_ANN_LABEL: the page maps an unknown value on purpose.
// - RATE_POOLS: the server writes the pool names as literals (board/view/rate_limits.rs), so
//   there is no list to read.
// - DECISION_LABEL_OF_KIND, TAB_OF_KIND: partial on purpose, a miss falls back to the general one.
// - TASK_HAND_WHY, TASK_READ_WHY, MV_REASONS: a miss shows the server's own sentence.
// - WORK_AGENT_TONE: a colour, neutral for an agent the page does not know.
// - TERMINAL_ENDS: close codes, checked by src/ui/tests/terminal-ends.test.js.

#[test]
fn the_page_has_a_word_for_every_value_the_server_sends() {
    use crate::board::view::{HumanCol, Progress};
    use crate::registry::AgentStatus;
    use crate::task::{DoneWhen, StopAt};

    assert_words("PHASE_LABEL", crate::registry::PHASES);
    assert_words("AGENT_COL_OF_PHASE", crate::registry::PHASES);
    assert_words("PC_X_KIND_LABEL", crate::mail::MESSAGE_KINDS);
    // Listed by hand, as `every!` cannot take a tuple variant. `Other` is a newer binary's word,
    // which the page maps to "unknown" on purpose.
    let statuses = [
        AgentStatus::Idle,
        AgentStatus::Running,
        AgentStatus::Waiting,
        AgentStatus::Done,
        AgentStatus::Failed,
    ];
    let _ = |s: AgentStatus| match s {
        AgentStatus::Idle
        | AgentStatus::Running
        | AgentStatus::Waiting
        | AgentStatus::Done
        | AgentStatus::Failed
        | AgentStatus::Other(_) => {}
    };
    assert_words("AGENT_STATES", statuses.iter().map(AgentStatus::as_str));
    let progress = every!(Progress: Merged, Done, Pr, Working, NotStarted);
    assert_words("WORK_PROGRESS", progress.map(serde_name));
    let columns = every!(HumanCol: Dispatch, Plan, Diff, Verify, PrReview, Question);
    assert_words("HUMAN_LABEL", columns.map(serde_name));
    assert_words("PARK_REASON_LABEL", crate::task::PARK_REASONS);
    let stops = every!(StopAt: Plan, Diff, All, Nothing, PlanOnly, PlanThenRun);
    assert_words("STOP_AT", stops.map(serde_name));
    let done = every!(DoneWhen: ReportOnly, Verify, Pr, Review);
    assert_words("DONE_WHEN", done.map(serde_name));
}

#[test]
fn the_page_has_a_word_for_every_pr_turn() {
    use crate::task::PrTurn;

    let turns = every!(
        PrTurn: Draft, Unrequested, OtherReviewer, Checks, Changes, Merge, CiFailed, Merged,
        Closed,
    );
    assert_words("WORK_PR_MOVED", turns.map(serde_name));
    // A PR nobody was asked to review has no pill of its own, by design.
    let pilled = turns.into_iter().filter(|t| *t != PrTurn::Unrequested);
    assert_words("PR_TURN", pilled.map(serde_name));
    // These tables speak only of a turn that waits on the person.
    let persons: Vec<String> = turns
        .into_iter()
        .filter(|t| t.persons())
        .map(serde_name)
        .collect();
    for table in ["PR_TURN_WAIT", "WORK_PR_NOW", "WORK_PR_WORDS"] {
        assert_words(table, &persons);
    }
}

#[test]
fn the_page_has_a_word_for_every_gate_value() {
    use crate::gate::Outcome as FindingOutcome;
    use crate::gate::{CLOSED, Kind, StopRule, TERMINAL};

    let kinds = every!(Kind: Plan, Diff, Verify, Dispatch, Issue, Question, Result, Relay);
    // Gates are sent through serde, and the work document's waits through `as_str`.
    assert_eq!(kinds.map(serde_name), kinds.map(Kind::as_str));
    for table in [
        "KINDS",
        "WAIT_OF_KIND",
        "WORK_GATE_WAIT",
        "QUESTION_ASK_OF_KIND",
        "QC_PRIMARY_OF_KIND",
    ] {
        assert_words(table, kinds.map(serde_name));
    }
    // A question is answered, not sent back.
    let sent_back = kinds.into_iter().filter(|k| *k != Kind::Question);
    assert_words("QC_SENDBACK_OF_KIND", sent_back.map(serde_name));

    let options: BTreeSet<String> = kinds.into_iter().flat_map(Kind::default_options).collect();
    // A button table without an option draws no button for it.
    for table in ["DECISION_LABEL", "BUTTONS", "BUTTON"] {
        assert_words(table, &options);
    }
    // What was answered is also a chosen proposal, or a gate closed without the board.
    let decided = options
        .iter()
        .map(String::as_str)
        .chain(["choice", CLOSED, TERMINAL]);
    assert_words("DECISION", decided);

    let rules = every!(StopRule: RoundLimit, VerifyFailed, ManualCheck, Unsure, StopAt);
    assert_words("STOP_RULE", rules.map(serde_name));
    let outcomes = every!(FindingOutcome: Open, Fixed, Declined);
    assert_words("OUTCOME", outcomes.map(serde_name));
}

#[test]
fn the_page_has_a_word_for_every_watch_value() {
    use crate::watch::{FailReason, WaitingState, WatchState};

    let states = every!(WatchState: Running, Stopped, Pending);
    assert_words("WATCH_STATUS", states.map(serde_name));
    let reasons = every!(
        FailReason: Fetch, BotAuthor, NoAuthor, BotEditor, Closed, NoCommentAuthor,
        TooManyComments, ClaimedElsewhere, NoWriteAccess, PermissionLookup, OwnTask,
    );
    assert_words("WATCH_CHECK_REASON", reasons.map(serde_name));
    let waiting = every!(WaitingState: Undecided, Unjudged, Taken, Starting);
    assert_words("WATCH_WAITING", waiting.map(serde_name));
}

#[test]
fn the_page_has_a_word_for_every_review_value() {
    use crate::others::State as OthersState;
    use crate::others::{Category, DoneReason, ReadOutcome, ReviewState};

    // The `serde(other)` values left out below stand for what a newer binary wrote: this one
    // never produces them.
    let states = every!(
        OthersState: Requested, AiReading, AiReady, Pushed, WaitingOnAuthor, Done, Unknown,
    );
    let states = states.into_iter().filter(|s| *s != OthersState::Unknown);
    assert_words("OTHERS_STATE", states.map(serde_name));
    let done = every!(DoneReason: Approved, Merged, Closed, Withdrawn, Unknown);
    let done = done.into_iter().filter(|r| *r != DoneReason::Unknown);
    assert_words("OTHERS_DONE_WORD", done.map(serde_name));
    let reviews = every!(ReviewState: Approved, ChangesRequested, Commented, Requested, Other);
    let reviews = reviews.into_iter().filter(|r| *r != ReviewState::Other);
    assert_words("PR_REVIEW_STATE", reviews.map(serde_name));
    let categories = every!(Category: Logic, Ui, Doc, Test, Resource);
    assert_words("PR_CATEGORY", categories.map(serde_name));
    let outcomes = every!(ReadOutcome: Addressed, Replied, Untouched);
    assert_words("PR_SINCE_STATUS", outcomes.map(serde_name));
}

#[test]
fn the_page_has_a_word_for_every_check_and_persona_mark() {
    use crate::board::CheckId;

    let checks = every!(CheckId: Config, Tmux, TmuxVersion, Gh, GhAuth, Mcp);
    for table in ["SC_LABELS", "EG_LABELS"] {
        assert_words(table, checks.map(|c| c.wire()));
    }
    let talking = crate::kernel::agents::PROGRAMS.iter();
    let talking = talking.flat_map(|program| program.process_names);
    assert_words("PC_TALK_AGENTS", talking);
    assert_words("PERSONA_SHAPES", crate::registry::SHAPES);
    assert_words("PERSONA_COLORS", crate::registry::COLORS);
}
