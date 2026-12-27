//! Helpers that more than one of these test files uses.

use crate::kernel::prompts::*;

/// A procedure's text with every run of whitespace squeezed to one space.
///
/// The procedures are hard-wrapped, so a phrase a guard looks for is as likely as not to
/// be split across two lines — and re-wrapping a paragraph must not decide whether a
/// guard holds.
pub(super) fn flow(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The span between two headings, for a section `section` cannot hold.
///
/// Step 2 of `adj-report` is a fenced block whose lines are the report's own `## ` headings, so
/// `section` — which ends at the next line starting `## ` — stops at the first line of
/// the template and reads none of the prose that follows it. A guard scoped that way
/// passes by finding nothing to object to.
pub(super) fn between(raw: &str, from: &str, to: &str) -> String {
    let start = format!("\n{from}");
    let at = raw
        .find(&start)
        .unwrap_or_else(|| panic!("no section starting `{from}`"));
    let rest = &raw[at + start.len()..];
    let end = rest
        .find(&format!("\n{to}"))
        .unwrap_or_else(|| panic!("no section starting `{to}` after `{from}`"));
    rest[..end].to_string()
}

/// One numbered section of a procedure, from its heading to the next one.
///
/// Section-scoped rather than whole-file: `--base` anywhere in 400 lines would satisfy
/// a substring check while the step that opens the PR carried none.
pub(super) fn section(raw: &str, heading: &str) -> String {
    // Anchored to the start of a line: `## 5. ` also matches inside `### 5. `, which is a
    // heading the procedures really use, and a guard that quietly read the wrong section
    // would pass by finding nothing to object to.
    let anchored = format!("\n{heading}");
    let at = raw
        .find(&anchored)
        .unwrap_or_else(|| panic!("no section starting `{heading}`"));
    let rest = &raw[at + anchored.len()..];
    let end = rest.find("\n## ").unwrap_or(rest.len());
    rest[..end].to_string()
}

/// One `###` step of a procedure, from its heading to the next heading of any level.
///
/// `section` stops at the next `## `, which for a `### ` step swallows every step after
/// it — a phrase the guard looks for could then be satisfied by a neighbouring step
/// while the one being inspected carried none.
pub(super) fn step(raw: &str, heading: &str) -> String {
    let body = section(raw, heading);
    let end = body.find("\n### ").unwrap_or(body.len());
    body[..end].to_string()
}

/// Assert that a condition is reached before the instruction it qualifies.
///
/// A procedure is read top to bottom and acted on as it is read, so a condition that
/// arrives after its imperative arrives too late: the reader has already done the thing
/// by the time it reaches the branch saying it does not apply. Both orders hold the same
/// words, so `contains` calls them equal — only the position says whether the qualifier
/// was ever in time to qualify anything.
pub(super) fn before(text: &str, condition: &str, imperative: &str) {
    let flowed: String = flow(text);
    let at = |needle: &str| {
        flowed
            .find(needle)
            .unwrap_or_else(|| panic!("`{needle}` is missing from:\n{text}"))
    };
    assert!(
        at(condition) < at(imperative),
        "`{imperative}` is reached before `{condition}` qualifies it:\n{text}"
    );
}

/// Assert that a needle appears exactly once in the section's text.
///
/// A needle that appears more than once in its section pins nothing: deleting the
/// occurrence the guard is about leaves it green. Both sides are flowed first, so a line
/// break in the procedure does not decide the count, and overlapping matches are counted
/// too: a needle that repeats into itself is still two places, not one.
pub(super) fn assert_once_in(text: &str, needle: &str, what: &str) {
    let flowed_text = flow(text);
    let flowed_needle = flow(needle);
    let count = flowed_text
        .char_indices()
        .filter(|(at, _)| flowed_text[*at..].starts_with(&flowed_needle))
        .count();
    match count {
        1 => {}
        0 => panic!("{what}: `{flowed_needle}` is missing from:\n{text}"),
        n => panic!(
            "{what}: `{flowed_needle}` appears {n} times, so it pins no single occurrence in:\n{text}"
        ),
    }
}

pub(super) fn part(name: &str, id: &str) -> String {
    let prompt = find(name).unwrap_or_else(|| panic!("no procedure {name}"));
    let (_, sections) = parts(prompt);
    sections
        .into_iter()
        .find(|s| s.id == id)
        .unwrap_or_else(|| panic!("no section {id} in {name}"))
        .text
        .to_string()
}
