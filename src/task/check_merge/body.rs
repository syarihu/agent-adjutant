//! Reading the body of a `done` or `draft-cleanup` message.
//!
//! The body is what a worker typed, so nothing here guesses: a value written another way than
//! the procedure says is left as it is, and the decision then refuses it.

/// The value of one `## <name>` heading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Field {
    Missing,
    /// The heading appears more than once: which one is meant cannot be told.
    Twice,
    /// The first line of the value block and the lines that follow it without a blank one.
    Value {
        first: String,
        more: Vec<String>,
    },
}

/// One occurrence of a heading.
struct Section<'a> {
    /// The rest of the heading line, or else the first non-blank line, and the non-blank lines
    /// directly after it.
    block: Vec<&'a str>,
    /// What is left of the section, up to the next heading.
    rest: Vec<&'a str>,
}

/// The rest of a heading line, when `line` is the heading `## <name>` itself.
fn heading_rest<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let rest = line.strip_prefix("## ")?.strip_prefix(name)?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}

/// Whether `line` is meant as the heading `name`, however it is written: any number of `#`,
/// any spacing around them and any case. `## Headline` is another word, not `## Head`.
fn written_as(line: &str, name: &str) -> bool {
    let line = line.trim_start();
    if !line.starts_with('#') {
        return false;
    }
    let mut rest = line.trim_start_matches('#').trim_start();
    for (at, word) in name.split(' ').enumerate() {
        if at > 0 {
            let after = rest.trim_start();
            if after.len() == rest.len() {
                return false;
            }
            rest = after;
        }
        if !rest
            .get(..word.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(word))
        {
            return false;
        }
        rest = &rest[word.len()..];
    }
    !rest.starts_with(char::is_alphanumeric)
}

/// Whether a line writes the heading `## <name>` wrongly. It would be passed over without a
/// word, so it is refused.
pub(super) fn miswritten(body: &str, name: &str) -> bool {
    body.lines()
        .any(|line| written_as(line, name) && heading_rest(line, name).is_none())
}

/// Whether any line is meant as the heading, however it is written: for a heading whose
/// presence makes the answer stricter.
pub(super) fn mentions_heading(body: &str, name: &str) -> bool {
    body.lines().any(|line| written_as(line, name))
}

/// Whether the heading is there, written exactly.
pub(super) fn has_heading(body: &str, name: &str) -> bool {
    body.lines().any(|line| heading_rest(line, name).is_some())
}

fn sections<'a>(body: &'a str, name: &str) -> Vec<Section<'a>> {
    let lines: Vec<&str> = body.lines().collect();
    let mut found = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let Some(first) = heading_rest(line, name) else {
            continue;
        };
        let mut after = lines[at + 1..]
            .iter()
            .copied()
            .take_while(|line| !line.starts_with("## "))
            .peekable();
        let mut block = Vec::new();
        if first.is_empty() {
            while after.next_if(|line| line.trim().is_empty()).is_some() {}
        } else {
            block.push(first);
        }
        while let Some(line) = after.next_if(|line| !line.trim().is_empty()) {
            block.push(line.trim());
        }
        found.push(Section {
            block,
            rest: after.map(str::trim).filter(|l| !l.is_empty()).collect(),
        });
    }
    found
}

/// A value without the backticks around it.
pub(super) fn unquoted(value: &str) -> &str {
    value.trim().trim_matches('`').trim()
}

/// The value of `## <name>`. A heading written wrongly somewhere counts as a second one.
pub(super) fn field(body: &str, name: &str) -> Field {
    if miswritten(body, name) {
        return Field::Twice;
    }
    match sections(body, name).as_slice() {
        [] => Field::Missing,
        [one] => Field::Value {
            first: unquoted(one.block.first().copied().unwrap_or("")).to_string(),
            more: one.block.iter().skip(1).map(|l| l.to_string()).collect(),
        },
        _ => Field::Twice,
    }
}

/// Every line of every `## <name>` section, the heading lines' own text included.
pub(super) fn all_lines<'a>(body: &'a str, name: &str) -> Vec<&'a str> {
    sections(body, name)
        .into_iter()
        .flat_map(|s| s.block.into_iter().chain(s.rest))
        .collect()
}

/// A login or a bot's name reduced to what two spellings of one bot share.
pub(super) fn normalised(name: &str) -> String {
    name.to_lowercase()
        .replace("[bot]", "")
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// Whether two names are one bot's (`CodeRabbit` and `coderabbitai[bot]`), for a name a person
/// typed. Not for a login: see `same_login`.
pub(super) fn same_bot(a: &str, b: &str) -> bool {
    let (a, b) = (normalised(a), normalised(b));
    !a.is_empty() && !b.is_empty() && (a.contains(&b) || b.contains(&a))
}

/// Whether the GitHub login is the listed bot's. `reviewBots` spells a login as GitHub does, so
/// only the case and the `[bot]` suffix, which not every answer carries, may differ.
pub(super) fn same_login(login: &str, listed: &str) -> bool {
    let plain = |name: &str| {
        let name = name.to_lowercase();
        name.strip_suffix("[bot]").unwrap_or(&name).to_string()
    };
    !plain(login).is_empty() && plain(login) == plain(listed)
}

/// GitHub's own reviewer, which reviews only when it is asked to. Another bot with `copilot`
/// in its name is a bot like any other.
pub(super) fn is_copilot(login: &str) -> bool {
    ["copilot-pull-request-reviewer", "copilot"]
        .iter()
        .any(|own| same_login(login, own))
}

/// The loose match of a typed name. A person writes "GitHub Copilot" for GitHub's reviewer,
/// whose login neither holds that name nor is held by it.
fn loosely(name: &str, listed: &str) -> bool {
    same_bot(name, listed) || (is_copilot(listed) && normalised(name).contains("copilot"))
}

/// Whether a word of a note, or several joined, is the listed bot's name: the whole of it at any
/// length, or how it starts (`CodeRabbit` for `coderabbitai[bot]`). Not a word found further
/// inside a login: "review" is not Copilot's `copilot-pull-request-reviewer`.
fn word_names(word: &str, listed: &str) -> bool {
    let (word, listed) = (normalised(word), normalised(listed));
    !word.is_empty() && (word == listed || (word.chars().count() >= 4 && listed.starts_with(&word)))
}

/// Whether the name a person typed stands for the listed bot `bot` and for no other. A name
/// equal as a login wins; else one equal without its punctuation, and else a loose match, each
/// only when one listed bot fits it.
pub(super) fn stands_for(name: &str, bot: &str, listed: &[String]) -> bool {
    if listed.iter().any(|l| same_login(name, l)) {
        return same_login(name, bot);
    }
    let alike = |l: &str| !normalised(l).is_empty() && normalised(l) == normalised(name);
    let any_alike = listed.iter().any(|l| alike(l));
    let fits = |l: &str| {
        if any_alike {
            alike(l)
        } else {
            loosely(name, l)
        }
    };
    // An entry listed twice is one bot.
    fits(bot)
        && listed
            .iter()
            .filter(|l| fits(l))
            .all(|l| same_login(l, bot))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BotStatus {
    Handled,
    NoFindings,
    RateLimited,
    NotStarted,
}

/// `<bot>: <status>`.
fn bot_line(line: &str) -> Option<(&str, BotStatus)> {
    let line = line.strip_prefix("- ").unwrap_or(line).trim();
    let (bot, status) = line.split_once(':')?;
    let bot = unquoted(bot);
    let status = unquoted(status).to_lowercase();
    let starts = |word: &str| {
        status
            .strip_prefix(word)
            .is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
    };
    let status = if starts("handled") {
        BotStatus::Handled
    } else if starts("no findings") {
        BotStatus::NoFindings
    } else if starts("rate limited") || starts("rate-limited") {
        BotStatus::RateLimited
    } else if starts("not started") {
        BotStatus::NotStarted
    } else {
        return None;
    };
    // `none` is the word for no bot, so it names none.
    (!bot.is_empty() && bot != "none").then_some((bot, status))
}

/// Nothing, or one parenthesised note.
pub(super) fn parenthesised_or_empty(note: &str) -> bool {
    if note.is_empty() {
        return true;
    }
    let mut depth = 0usize;
    for (at, c) in note.char_indices() {
        match c {
            '(' => depth += 1,
            // One that closes nothing is not part of a note.
            ')' if depth == 0 => return false,
            ')' => depth -= 1,
            _ => {}
        }
        // Outside the parentheses anywhere but after the last of them.
        if depth == 0 && (c != ')' || at + 1 != note.len()) {
            return false;
        }
    }
    depth == 0
}

/// `none`, alone or with one parenthesised note: `none yet` says something else.
fn none_line(line: &str) -> bool {
    let line = line.strip_prefix("- ").unwrap_or(line).trim();
    unquoted(line)
        .strip_prefix("none")
        .is_some_and(|rest| parenthesised_or_empty(rest.strip_prefix('`').unwrap_or(rest).trim()))
}

fn says_rate_limited(line: &str) -> bool {
    let line = line.to_lowercase();
    line.contains("rate limited") || line.contains("rate-limited")
}

/// What the `## Review bots` sections say, all of them read.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct ReviewBots {
    pub(super) missing: bool,
    /// A line of a value is neither `none` nor `<bot>: <status>`, or a value is empty.
    pub(super) malformed: bool,
    pub(super) lines: Vec<(String, BotStatus)>,
    /// One entry per rate limit that stops the merge: the listed bot it is about, when that
    /// can be told. A limit of a bot that is not listed is not here.
    pub(super) rate_limited: Vec<Option<String>>,
    pub(super) not_started: bool,
}

/// Read the sections against `listed`, the config's `reviewBots`.
pub(super) fn review_bots(body: &str, listed: &[String]) -> ReviewBots {
    let sections = sections(body, "Review bots");
    let mut bots = ReviewBots {
        missing: sections.is_empty(),
        malformed: miswritten(body, "Review bots"),
        ..ReviewBots::default()
    };
    let listed_as = |bot: &str| listed.iter().find(|l| stands_for(bot, l, listed)).cloned();
    // A name that normalises to nothing, or an empty entry of the list, is never "not listed".
    let unlisted = |bot: &str| {
        !normalised(bot).is_empty()
            && listed
                .iter()
                .all(|l| !normalised(l).is_empty() && !loosely(bot, l))
    };
    // Whether a status speaks of a listed bot too, so that the limit may not be the line's own
    // bot's.
    let names_listed = |line: &str| {
        line.split_once(':').is_some_and(|(_, status)| {
            let words: Vec<&str> = status
                .split(|c: char| !c.is_alphanumeric())
                .filter(|word| !word.is_empty())
                .collect();
            // A name may be written in several words: "PR Agent", "pr-agent".
            (0..words.len()).any(|from| {
                (from + 1..=words.len()).any(|to| {
                    let name = words[from..to].concat();
                    listed.iter().any(|l| word_names(&name, l))
                })
            })
        })
    };
    // A line with a rate limit in it stops the merge, unless it is an unlisted bot's own line
    // whose status is the limit: in any other line it may be said of a listed bot.
    let stops = |line: &str| {
        if !says_rate_limited(line) || listed.is_empty() {
            return None;
        }
        match bot_line(line) {
            Some((bot, BotStatus::RateLimited)) if unlisted(bot) && !names_listed(line) => None,
            Some((bot, _)) => Some(listed_as(bot)),
            None => Some(None),
        }
    };
    for section in &sections {
        bots.malformed |= section.block.is_empty();
        for line in section.block.iter().chain(&section.rest) {
            let lower = line.to_lowercase();
            bots.not_started |= lower.contains("not started") || lower.contains("not-started");
            bots.rate_limited.extend(stops(line));
        }
        for line in &section.block {
            match bot_line(line) {
                Some((bot, status)) => bots.lines.push((bot.to_string(), status)),
                None => bots.malformed |= !none_line(line),
            }
        }
    }
    bots
}

/// Whether `text` speaks of a pull request: a URL (the API's `.../pulls/12` too), `#12`, or the
/// words themselves, unless they say that there is none ("no PR", "PR なし").
pub(super) fn names_a_pr(text: &str) -> bool {
    let text = text.to_lowercase();
    let digit_first = |rest: &str| rest.starts_with(|c: char| c.is_ascii_digit());
    if text.contains("/pull/")
        || text.contains("/pulls/")
        || text
            .match_indices('#')
            .any(|(at, _)| digit_first(&text[at + 1..]))
    {
        return true;
    }
    ["pr", "pull request"].iter().any(|word| {
        text.match_indices(word).any(|(at, _)| {
            let before = &text[..at];
            let rest = &text[at + word.len()..];
            let rest = rest.strip_prefix('s').unwrap_or(rest);
            // Inside another word, as in "prompt" or "improved".
            if before.ends_with(|c: char| c.is_ascii_alphanumeric())
                || rest.starts_with(|c: char| c.is_ascii_alphabetic())
            {
                return false;
            }
            let numbered = digit_first(
                rest.trim_start_matches(|c: char| c.is_whitespace() || ":-#".contains(c)),
            );
            let denied = before
                .split(|c: char| !c.is_alphanumeric())
                .rfind(|word| !word.is_empty())
                .is_some_and(|word| word == "no" || word == "without")
                || ["なし", "無し"]
                    .iter()
                    .any(|none| rest.trim_start().starts_with(none));
            numbered || !denied
        })
    })
}

/// The URLs `text` names that look like a pull request's.
pub(super) fn pr_urls(text: &str) -> Vec<&str> {
    text.split(|c: char| c.is_whitespace() || !c.is_ascii() || "()<>[]{}\"'`,;|".contains(c))
        .filter_map(|piece| {
            let at = piece.find("https://").or_else(|| piece.find("http://"))?;
            let url = piece[at..].trim_end_matches(['.', ':', '!', '?']);
            (url.contains("/pull/") || url.contains("/pulls/")).then_some(url)
        })
        .collect()
}
