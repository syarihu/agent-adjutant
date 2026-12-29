//! Reading what an agent's screen shows and whether it is safe to type into.
use serde::{Deserialize, Serialize};

use crate::infra::agent::Agent;
use crate::infra::terminal::*;

/// A box at the bottom of the screen with more than this under it is not an input box but
/// something drawn over one. The list of background agents under the box is not counted.
pub(super) const MAX_LINES_BELOW_INPUT: usize = 5;

/// What an agent's screen says it is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneState {
    /// Sitting at an empty input prompt: the one state a wake is typed into.
    Idle,
    /// A question, a permission prompt or a menu is up, and Enter would answer it.
    Asking,
    /// There is text in the input box: a person is midway through writing.
    Typing,
    /// In the middle of a turn. Typed text would be taken as a message to the running turn
    /// rather than the next one, which the wake was not written for.
    Working,
    /// The pane is scrolled back or searching (tmux copy mode); keys go to tmux, not the agent.
    CopyMode,
    /// Claude Code's ctrl+o transcript view, which takes the place of the input box: keys typed
    /// now go to the viewer, not to the prompt.
    Transcript,
    /// None of the above could be told from the screen.
    Unknown,
}

impl PaneState {
    /// Why nothing was typed, for whoever is told the wake did not happen.
    pub fn why_not_typed(self) -> &'static str {
        match self {
            PaneState::Idle => "its prompt is empty",
            PaneState::Asking => "its screen shows a question or a menu",
            PaneState::Typing => "there is text typed at its prompt",
            PaneState::Working => "it is in the middle of a turn",
            PaneState::CopyMode => "its pane is in tmux copy mode",
            PaneState::Transcript => {
                "the ctrl+o transcript view is open (press ctrl+o or esc in that tab to close it)"
            }
            PaneState::Unknown => "its screen was not recognised",
        }
    }
}

/// The character an agent draws in front of its input line. Old messages in the transcript
/// start with it too; the box around the live one is what tells them apart.
fn prompt_glyph(agent: Agent) -> char {
    match agent {
        Agent::Agy => '>',
        _ => '❯',
    }
}

/// Lines that mean a choice is on screen and Enter would make it, whichever agent draws it.
const ASKING_HINTS: &[&str] = &["(y/n)", "[y/n]", "(yes/no)", "[yes/no]"];
const CLAUDE_ASKING_HINTS: &[&str] = &[
    "esc to cancel",
    "enter to select",
    "enter to confirm",
    "tab to amend",
];
// agy's footer says `esc to cancel` while it works as well as while it asks, so that is not a
// marker for it; the navigation hint is only ever drawn with a list.
const AGY_ASKING_HINTS: &[&str] = &["↑/↓ navigate"];
// Empty-prompt placeholder hints agy draws after `>` that are not typed text.
// Only wording confirmed from a real screen or official docs belongs here.
// A live agy 1.6.1 capture shows no SGR faint attribute on the hint, only a theme-dependent
// foreground colour, with the cursor resting right after `> `.
const AGY_EMPTY_PROMPT_HINTS: &[&str] =
    &["Auto mode: edits & safe commands auto-approved (shift+tab to cycle)"];
// agy 1.6.5 cuts the empty-prompt hint onto one line with ASCII `...` when the pane is narrower
// than the full hint, leaving one column of right margin (prompt line length == border_width - 1).
const AGY_CUT_HINT_SUFFIX: &str = "...";
// Long enough that casually typed text beginning with the hint words is not mistaken for it;
// at 30 columns the visible prefix is 24 characters.
const AGY_CUT_HINT_MIN_PREFIX: usize = 20;

fn agy_empty_prompt_hint(text: &str) -> bool {
    AGY_EMPTY_PROMPT_HINTS.contains(&text)
}

/// Whether `input` holds an agy empty-prompt hint cut with `...` because the pane is too narrow
/// for the full wording. Requires a single-row box whose rendered prompt line fills the exact
/// `border_width - 1` column budget agy 1.6.5 cuts to, a prefix at least `AGY_CUT_HINT_MIN_PREFIX`
/// characters long, and SGR styling (faint or non-default foreground colour) on every non-blank
/// character after `>`. Typed text uses the terminal's default foreground, so even typing the
/// exact cut string and moving the cursor back to `> ` stays `PaneState::Typing`.
fn agy_cut_empty_prompt_hint(lines: &[Line], input: &InputBox) -> bool {
    if input.bottom != input.top + 2 {
        return false;
    }
    let (Some(first), Some(bottom)) = (lines.get(input.top + 1), lines.get(input.bottom)) else {
        return false;
    };
    let Some(prefix) = input.text.strip_suffix(AGY_CUT_HINT_SUFFIX) else {
        return false;
    };
    if prefix.chars().count() < AGY_CUT_HINT_MIN_PREFIX {
        return false;
    }
    if !styled_after_glyph(&first.raw, '>') {
        return false;
    }
    let leading = first
        .plain
        .chars()
        .take_while(|c| c.is_whitespace())
        .count();
    let border_width = bottom.plain.trim().chars().count();
    let available = border_width.saturating_sub(1);
    let line_len = first.plain.trim_end().chars().count();
    if line_len != available {
        return false;
    }
    AGY_EMPTY_PROMPT_HINTS.iter().any(|hint| {
        prefix.len() < hint.len()
            && hint.starts_with(prefix)
            && leading + 2 + hint.chars().count() > available
    })
}

/// Whether the cursor sits on the prompt line right after `> `, where agy parks it over an
/// empty-prompt placeholder hint. Typing a matching draft moves the cursor away from there.
///
/// Known limits:
/// - `capture-pane -J` joins soft-wrapped rows above the box while `#{cursor_y}` counts physical
///   rows, so a soft-wrapped line above the prompt fails closed as `PaneState::Typing`.
/// - A draft equal to the hint with the cursor moved back to `leading + 2` (or with only blank
///   lines added below it) cannot be distinguished without a theme-independent attribute.
fn agy_cursor_at_hint_start(lines: &[Line], prompt_row: usize, screen: &PaneScreen) -> bool {
    if screen.cursor_y as usize != prompt_row {
        return false;
    }
    let Some(first) = lines.get(prompt_row) else {
        return false;
    };
    let leading = first
        .plain
        .chars()
        .take_while(|c| c.is_whitespace())
        .count();
    let trimmed = first.plain.trim_start();
    let Some(after_prefix) = trimmed.strip_prefix("> ") else {
        return false;
    };
    !after_prefix.starts_with(char::is_whitespace) && screen.cursor_x as usize == leading + 2
}

/// A line the spinner is drawn on. Claude counts the seconds it has been at it in brackets
/// after an ellipsis (`✻ … (3s · thinking)`, and `1m 5s` once it passes a minute), with a verb the user can change, so it is the
/// shape that is looked for; the line left behind when a turn ends (`✻ Baked for 4s · done`)
/// has no ellipsis and no brackets.
fn claude_spinner(line: &str) -> bool {
    let line = line.trim_start();
    let Some(first) = line.chars().next() else {
        return false;
    };
    if !"✻✽✶✳✢·*".contains(first) {
        return false;
    }
    // Before the first tick there is no timer yet: `✻ Pondering…`. Not with the dot, which
    // also leads ordinary list lines.
    if first != '·' && line.trim_end().ends_with('…') {
        return true;
    }
    let Some((_, rest)) = line.split_once("… (") else {
        return false;
    };
    // The timer is `3s`, then `1m 5s`, then `1h 2m`: a turn of a minute or more still counts.
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    digits > 0 && rest[digits..].starts_with(['h', 'm', 's'])
}

/// agy draws a braille spinner in front of what it is doing.
fn agy_spinner(line: &str) -> bool {
    line.trim_start()
        .chars()
        .next()
        .is_some_and(|c| ('\u{2800}'..='\u{28ff}').contains(&c))
}

/// The mode line Claude draws under the input box (`⏵⏵ auto mode on (shift+tab to cycle)`,
/// `⏸ manual mode on`): the footer that carries `esc to interrupt` while a turn runs.
fn claude_mode_line(line: &str) -> bool {
    line.trim_start().starts_with(['⏵', '⏸'])
}

/// The footer of a turn that is running: `esc to interrupt` after the mode. The footer is cut
/// to the pane's width with an ellipsis, so in a narrow pane it reads `esc to i…`, and the
/// fullscreen UI draws no spinner line while the reply streams: the footer is then the only
/// sign of the turn. A cut that is a prefix of the words (three characters or more) counts,
/// but only as the last segment of a mode line, after a `·`. `e…`, `es…` and a bare `…` are
/// left out on purpose: too short to tell from the cut `← for agents` hint or from nothing at
/// all, and a turn taken for idle there is the lesser harm than an idle one taken for running.
///
/// Only the footer's own row says so: a transcript line that reads like a cut footer (a diff
/// or tool output quoting one) is not a turn, so callers look at the footer's row alone, under
/// the box (`claude_turn_running`) or on the bottom line when there is no box.
fn claude_running_footer(line: &str) -> bool {
    line.to_lowercase().contains("esc to interrupt") || claude_cut_running_footer(line)
}

/// The cut forms of `claude_running_footer`: a mode line ending in a prefix of the words.
fn claude_cut_running_footer(line: &str) -> bool {
    if !claude_mode_line(line) {
        return false;
    }
    let mut segments = line.rsplit('·');
    let last = segments.next().unwrap_or_default().trim();
    if segments.next().is_none() {
        return false;
    }
    let Some(cut) = last.strip_suffix('…') else {
        return false;
    };
    let cut = cut.trim().to_lowercase();
    cut.chars().count() >= 3 && "esc to interrupt".starts_with(&cut)
}

/// agy is working when a row of its screen carries its spinner or `esc to cancel`. Claude is
/// read by `claude_turn_running` instead, which looks at where the signs are drawn.
fn agy_working_marker(line: &str) -> bool {
    agy_spinner(line)
        || line
            .to_lowercase()
            .trim_start()
            .starts_with("esc to cancel")
}

/// Whether a turn is running, for a Claude screen whose input box is found and empty.
///
/// The transcript above the box can quote what the signs look like (a reply that says `esc to
/// interrupt`, a tool output holding a `✻ Pondering… (6s · thinking)` line), so the signs only
/// count where Claude draws them, and a turn taken for idle is the worse harm than the other
/// way round:
/// - the footer, under the box and above the background-agent list (an agent row whose
///   description quotes the words is not it);
/// - the live spinner, which is at column 0 with only blank or indented rows (the tip, the
///   terminal hint, right-aligned hints) between it and the box's top border. Transcript
///   text is drawn indented under `⏺`/`⎿`/`❯`, so the first row at column 0 above the box
///   is what decides: a spinner, or something else that ends the walk.
fn claude_turn_running(lines: &[Line], input: &InputBox) -> bool {
    let under = &lines[input.bottom + 1..];
    let list_from = agent_list_start(under).unwrap_or(under.len());
    if under[..list_from]
        .iter()
        .any(|l| claude_running_footer(&l.plain))
    {
        return true;
    }
    lines[..input.top]
        .iter()
        .rev()
        .find(|l| !l.plain.trim().is_empty() && !l.plain.starts_with(char::is_whitespace))
        .is_some_and(|l| claude_spinner(&l.plain))
}

/// `line` without the escape sequences `capture-pane -e` puts in it: control sequences
/// (`ESC [ … m`), operating-system commands up to their BEL or `ESC \` terminator (the
/// hyperlinks Claude draws, `ESC ] 8 ; ; url ESC \ text ESC ] 8 ; ; ESC \`, keep their text and
/// lose the rest), a character-set designation (`ESC ( B`) and any other two-character escape
/// (`ESC 7`).
pub(super) fn strip_escapes(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        match chars.get(i) {
            Some('[') => {
                i += 1;
                // A control sequence ends at its first byte in @..~.
                while let Some(&c) = chars.get(i) {
                    i += 1;
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            Some(']') => {
                i += 1;
                while let Some(&c) = chars.get(i) {
                    if c == '\x07' {
                        i += 1;
                        break;
                    }
                    if c == '\x1b' {
                        // `ESC \` ends it. Any other `ESC` is a cut-off command's end, and the
                        // start of the next sequence, which is read as one.
                        if chars.get(i + 1) == Some(&'\\') {
                            i += 2;
                        }
                        break;
                    }
                    i += 1;
                }
            }
            Some('(' | ')') => {
                i += 1;
                if chars.get(i).is_some_and(|c| (' '..='~').contains(c)) {
                    i += 1;
                }
            }
            // Another two-character escape ends in a printable ASCII byte. Anything else after
            // the ESC (a letter of another script, a control) is text and is kept.
            Some(c) if (' '..='~').contains(c) => i += 1,
            _ => {}
        }
    }
    out
}

/// Whether everything drawn after the prompt glyph on this line is drawn faint or with a
/// non-default foreground colour. Live agy 1.6.5 draws its empty-prompt hint with a theme
/// foreground colour (`\x1b[38;5;109m`), while user-typed text uses the default foreground.
fn styled_after_glyph(raw: &str, glyph: char) -> bool {
    sgr_after_glyph(raw, glyph, true)
}

fn sgr_after_glyph(raw: &str, glyph: char, allow_colored_fg: bool) -> bool {
    let mut faint = false;
    let mut colored_fg = false;
    let mut past_glyph = false;
    let mut any = false;
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() != Some(&'[') {
                continue;
            }
            chars.next();
            let mut params = String::new();
            let mut last = ' ';
            for c in chars.by_ref() {
                last = c;
                if ('@'..='~').contains(&c) {
                    break;
                }
                params.push(c);
            }
            if last == 'm' {
                let mut parts = params.split(';');
                while let Some(p) = parts.next() {
                    match p {
                        "" | "0" => {
                            faint = false;
                            colored_fg = false;
                        }
                        "22" => faint = false,
                        "2" => faint = true,
                        "39" => colored_fg = false,
                        "30" | "31" | "32" | "33" | "34" | "35" | "36" | "37" | "90" | "91"
                        | "92" | "93" | "94" | "95" | "96" | "97" => colored_fg = true,
                        // A colour's own arguments are not attributes: `38;5;2` is not faint.
                        "38" => {
                            let mode = parts.next();
                            let skip = if mode == Some("2") { 3 } else { 1 };
                            let mut complete = matches!(mode, Some("2" | "5"));
                            for _ in 0..skip {
                                if parts.next().is_none() {
                                    complete = false;
                                }
                            }
                            if complete {
                                colored_fg = true;
                            }
                        }
                        "48" => {
                            let skip = if parts.next() == Some("2") { 3 } else { 1 };
                            for _ in 0..skip {
                                parts.next();
                            }
                        }
                        _ => {}
                    }
                }
            }
            continue;
        }
        if !past_glyph {
            past_glyph = c == glyph;
        } else if !c.is_whitespace() {
            any = true;
            if !faint && !(allow_colored_fg && colored_fg) {
                return false;
            }
        }
    }
    any
}

/// The bottom line of the ctrl+o transcript view, which has no input box: `Showing detailed
/// transcript · ctrl+o to toggle · ? for shortcuts`, cut to the width in a narrow pane. Only
/// that line counts, and only as the last one on screen: a transcript line that quotes the
/// words is output.
fn claude_transcript_footer(plain: &str) -> bool {
    plain.trim().starts_with("Showing detailed transcript")
}

/// A row of the list Claude draws under the mode line while background agents run: the
/// `⏺ main` row and one `◯ <agent> …` row for each of them.
fn is_agent_row(plain: &str) -> bool {
    plain.trim_start().starts_with(['⏺', '◯', '●', '○'])
}

/// Where the background-agent list begins in `lines`: a `⏺ main` row after which every row
/// that is not blank is one of the list's. The list runs to the bottom of the screen, so a
/// `⏺ main` followed by anything else (output that happens to start so) is not it.
fn agent_list_start(lines: &[Line]) -> Option<usize> {
    let main_row = |plain: &str| {
        plain
            .trim()
            .strip_prefix("⏺ main")
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
    };
    (0..lines.len()).find(|&at| {
        main_row(&lines[at].plain)
            && lines[at + 1..]
                .iter()
                .all(|l| l.plain.trim().is_empty() || is_agent_row(&l.plain))
    })
}

/// A line that is a horizontal rule: the edge of the input box.
fn is_border(plain: &str) -> bool {
    let line = plain.trim();
    line.starts_with("───") && line.chars().filter(|&c| c == '─').count() >= 10
}

/// The top edge of the input box: a rule, or one with the session's name drawn into it
/// (`────── adjutant-read-x ─`, from `claude -n`). The name takes room from the rule, so in a
/// narrow pane too few dashes are left for `is_border` (or none before the name). Whatever
/// ends in ` ─` after some text is taken for it; the box still needs its prompt line right
/// below and its full bottom rule, so a transcript line that ends so does not make one.
fn is_box_top(plain: &str) -> bool {
    let line = plain.trim();
    is_border(plain) || (line.ends_with(" ─") && !line.trim_end_matches('─').trim_end().is_empty())
}

/// A line that is one of a numbered list's items with the pointer on it: `❯ 1. Yes`.
fn is_pointed_option(plain: &str) -> bool {
    let line = plain.trim_start();
    let Some(rest) = line.strip_prefix(['❯', '>', '›']) else {
        return false;
    };
    let rest = rest.trim_start();
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    digits > 0 && rest[digits..].starts_with(['.', ')'])
}

struct Line {
    raw: String,
    plain: String,
}

struct InputBox {
    /// What is typed in it, apart from a suggestion the agent drew there.
    text: String,
    /// The row of its top border.
    top: usize,
    /// The row of its bottom border.
    bottom: usize,
}

/// The input box nearest the bottom: a line starting with the prompt glyph that has a border
/// above it (which may carry the session's name) and, further down, another one.
fn input_box(agent: Agent, lines: &[Line]) -> Option<InputBox> {
    let glyph = prompt_glyph(agent);
    for top in (0..lines.len().saturating_sub(1)).rev() {
        if !is_box_top(&lines[top].plain) || !lines[top + 1].plain.trim_start().starts_with(glyph) {
            continue;
        }
        let Some(bottom) = (top + 2..lines.len()).find(|&i| is_border(&lines[i].plain)) else {
            continue;
        };
        // The list of background agents grows by a row for each of them, and is no sign of
        // something drawn over the box, so it is not counted.
        let under = &lines[bottom + 1..];
        let shown = |rows: &[Line]| rows.iter().filter(|l| !l.plain.trim().is_empty()).count();
        let below = shown(under) - agent_list_start(under).map_or(0, |at| shown(&under[at..]));
        if below > MAX_LINES_BELOW_INPUT {
            continue;
        }
        let first = &lines[top + 1];
        let mut text = first
            .plain
            .trim_start()
            .trim_start_matches(glyph)
            .trim()
            .to_string();
        let suggestion = if agent == Agent::Claude {
            let box_raw = lines[top + 1..bottom]
                .iter()
                .map(|l| l.raw.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            claude_suggestion_after_glyph(&box_raw, glyph)
        } else {
            false
        };
        if suggestion {
            text.clear();
        } else {
            for line in &lines[top + 2..bottom] {
                text.push(' ');
                text.push_str(line.plain.trim());
            }
        }
        return Some(InputBox {
            text: text.trim().to_string(),
            top,
            bottom,
        });
    }
    None
}

/// What `pane_state` decided, and what it found typed in the input box on the way.
struct Reading {
    state: PaneState,
    typed: String,
}

/// Whether the last spinner line has nothing under it but what Claude draws around its box:
/// rules, the mode line, the background-agent list, right-aligned hints and a tip. A turn is
/// running, and the box is drawn in a way not known (so it was not found); anything else
/// under the spinner is something this does not know, which is left unrecognised.
fn claude_spinner_over_chrome(lines: &[Line]) -> bool {
    let Some(spinner) = lines.iter().rposition(|l| claude_spinner(&l.plain)) else {
        return false;
    };
    let under = &lines[spinner + 1..];
    let list_from = agent_list_start(under).unwrap_or(under.len());
    under[..list_from].iter().all(|l| {
        let plain = l.plain.as_str();
        let line = plain.trim();
        let indent = plain.chars().take_while(|c| c.is_whitespace()).count();
        line.is_empty()
            || is_border(plain)
            || claude_mode_line(line)
            || indent >= RIGHT_ALIGNED_INDENT
            || line
                .strip_prefix('⎿')
                .is_some_and(|rest| rest.trim_start().starts_with("Tip:"))
    })
}

fn read_pane(agent: Agent, screen: &PaneScreen) -> Reading {
    let reading = |state| Reading {
        state,
        typed: String::new(),
    };
    if agent == Agent::Generic {
        return reading(PaneState::Idle);
    }
    if screen.in_mode {
        return reading(PaneState::CopyMode);
    }
    let lines: Vec<Line> = screen
        .text
        .lines()
        .map(|raw| Line {
            plain: strip_escapes(raw),
            raw: raw.to_string(),
        })
        .collect();
    let hints = match agent {
        Agent::Agy => AGY_ASKING_HINTS,
        _ => CLAUDE_ASKING_HINTS,
    };
    let bottom_line = lines.iter().rev().find(|l| !l.plain.trim().is_empty());
    // The transcript view is looked for first: it draws no box, so a line of the transcript
    // that echoes something the person typed (`❯ 1. do this`) would be taken for a menu.
    if agent == Agent::Claude && bottom_line.is_some_and(|l| claude_transcript_footer(&l.plain)) {
        return reading(PaneState::Transcript);
    }
    let input = input_box(agent, &lines);
    // A pointed option is looked for only where a question would be drawn. Above a live input
    // box is the transcript, where an echo of what the person once typed (`❯ 1. do this`)
    // looks the same; a real menu or question replaces the box, so with none on screen every
    // line counts. The box's own line is above its bottom border and is not looked at, so
    // someone typing `1. foo` is still typing.
    let pointed_from = input.as_ref().map_or(0, |b| b.bottom + 1);
    let asking = lines.iter().enumerate().any(|(row, l)| {
        let lower = l.plain.to_lowercase();
        (row >= pointed_from && is_pointed_option(&l.plain))
            || ASKING_HINTS.iter().any(|h| lower.contains(h))
            || hints.iter().any(|h| lower.contains(h))
    });
    if asking {
        return reading(PaneState::Asking);
    }
    let Some(input) = input else {
        // The box is not found when the screen is not the agent's, but also when it is drawn in
        // a way not known; a running footer is still read, so the turn is not typed into. It
        // is looked for after the questions above, which win, and only on the bottom line,
        // where the footer is drawn, as the mode line it is (output that only mentions the
        // keys is not one).
        if agent == Agent::Claude
            && (bottom_line
                .is_some_and(|l| claude_mode_line(&l.plain) && claude_running_footer(&l.plain))
                || claude_spinner_over_chrome(&lines))
        {
            return reading(PaneState::Working);
        }
        return reading(PaneState::Unknown);
    };
    let agy_hint = agent == Agent::Agy
        && (agy_empty_prompt_hint(&input.text) || agy_cut_empty_prompt_hint(&lines, &input))
        && agy_cursor_at_hint_start(&lines, input.top + 1, screen);
    if !agy_hint && !input.text.is_empty() {
        return Reading {
            state: PaneState::Typing,
            typed: input.text,
        };
    }
    let working = match agent {
        Agent::Claude => claude_turn_running(&lines, &input),
        _ => lines.iter().any(|l| agy_working_marker(&l.plain)),
    };
    if working {
        return reading(PaneState::Working);
    }
    reading(PaneState::Idle)
}

/// The longest line `last_output_line` returns, in characters.
pub(super) const LAST_LINE_CHARS: usize = 200;

/// A line indented at least this far is the agent's right-aligned chrome (the effort level, a
/// key hint), not something it wrote. This can drop a line of output that really is indented
/// that deep; that is traded for not showing Claude's hints as the last thing it said.
const RIGHT_ALIGNED_INDENT: usize = 24;

/// The footer a menu or a question draws to say which keys answer it.
fn is_key_hint(line: &str) -> bool {
    let lower = line.trim().to_lowercase();
    let hint = |s: &str| s.starts_with("enter to select") || s.starts_with("esc to cancel");
    // Either the hint itself, or one of several joined by the dot a footer separates them with;
    // a sentence that only mentions the keys is output.
    hint(&lower) || (lower.contains('·') && lower.split('·').any(|part| hint(part.trim())))
}

/// Lines an agent draws between its output and its input box that are not output: hints about
/// itself and about the terminal it found itself in.
fn is_chrome(plain: &str) -> bool {
    let line = plain.trim();
    let indent = plain.chars().take_while(|c| c.is_whitespace()).count();
    indent >= RIGHT_ALIGNED_INDENT
        || line
            .strip_prefix('⎿')
            .is_some_and(|rest| rest.trim_start().starts_with("Tip:"))
        || line.starts_with("tmux detected")
        || claude_mode_line(line)
        || is_key_hint(line)
}

/// The last thing the agent wrote, as one line of what its screen shows: the last line above
/// the input box that has anything in it, without the escapes and the agent's own chrome, cut
/// to `LAST_LINE_CHARS`. A screen with no input box (a generic agent's, or one showing a menu)
/// gives its last line. `None` for a blank screen.
pub fn last_output_line(agent: Agent, screen: &PaneScreen) -> Option<String> {
    let lines: Vec<Line> = screen
        .text
        .lines()
        .map(|raw| Line {
            plain: strip_escapes(raw),
            raw: raw.to_string(),
        })
        .collect();
    let end = match agent {
        Agent::Generic => lines.len(),
        _ => input_box(agent, &lines).map_or(lines.len(), |b| b.top),
    };
    let line = lines[..end]
        .iter()
        .rev()
        .map(|l| l.plain.as_str())
        .find(|l| !l.trim().is_empty() && !is_border(l) && !is_chrome(l))?
        .trim();
    let mut chars = line.chars();
    let cut: String = chars.by_ref().take(LAST_LINE_CHARS).collect();
    Some(if chars.next().is_some() {
        format!("{}…", cut.trim_end())
    } else {
        cut
    })
}

/// The most rows a dialog's directory is read over: each break doubles what it can stand for.
const MAX_PATH_ROWS: usize = 4;

/// The question an agent asks, before it does anything, about the directory it was started in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustDialog {
    /// The directory the dialog names, as it is drawn (a home directory may be written `~/`),
    /// a wrapped path joined without a separator: for telling a person which directory it was.
    pub dir: String,
    /// Every directory the drawn rows can stand for, which is all that may be compared. A path
    /// the agent's layout wrapped has lost what was at the break: a space, or nothing inside a
    /// word. So each break is read both ways, and a one-row path has the one spelling.
    pub spellings: Vec<String>,
    /// Whether the pointer is already on "Yes, I trust this folder" (agy's starts there,
    /// Claude Code's starts on "No, exit").
    pub yes_pointed: bool,
}

fn path_spellings(rows: &[&str]) -> (String, Vec<String>) {
    let dir = rows.concat();
    let mut spellings = vec![rows[0].to_string()];
    for row in &rows[1..] {
        spellings = spellings
            .iter()
            .flat_map(|s| [format!("{s}{row}"), format!("{s} {row}")])
            .collect();
    }
    (dir, spellings)
}

/// The next run of non-empty trimmed lines starting at or after `from`, with its `(start, end)`
/// bounds in `lines`.
fn next_block(lines: &[Line], from: usize) -> Option<(usize, usize, Vec<&str>)> {
    let start = (from..lines.len()).find(|&i| !lines[i].plain.trim().is_empty())?;
    let end = (start..lines.len())
        .find(|&i| lines[i].plain.trim().is_empty())
        .unwrap_or(lines.len());
    let rows = lines[start..end].iter().map(|l| l.plain.trim()).collect();
    Some((start, end, rows))
}

/// Whether `line` is the option `label`, returning `Some(true)` when pointed and `Some(false)`
/// when unpointed, or `None` if it is neither.
fn option_pointed(line: &str, label: &str) -> Option<bool> {
    let trimmed = line.trim();
    if trimmed == label {
        return Some(false);
    }
    trimmed
        .strip_prefix(['❯', '>'])
        .is_some_and(|rest| rest.trim_start() == label)
        .then_some(true)
}

/// The redrawn folder-trust dialog Claude Code 2.1.353+ draws. Because its question is short
/// (`Trust this folder?`), it requires the full layout rather than the question alone: no input
/// box and not the ctrl+o transcript view, the exact question line, 1..=`MAX_PATH_ROWS` path rows
/// (with a consistent leading `│ ` stripped when wrapped), the warning block, both options in
/// order with exactly one pointed, and the confirm/cancel footer at the end of the screen.
fn claude_trust_dialog_new(lines: &[Line]) -> Option<TrustDialog> {
    if input_box(Agent::Claude, lines).is_some() {
        return None;
    }
    if lines
        .iter()
        .rev()
        .find(|l| !l.plain.trim().is_empty())
        .is_some_and(|l| claude_transcript_footer(&l.plain))
    {
        return None;
    }
    let at = lines
        .iter()
        .rposition(|l| l.plain.trim() == "Trust this folder?")?;
    let (_, path_end, raw_rows) = next_block(lines, at + 1)?;
    if raw_rows.is_empty() || raw_rows.len() > MAX_PATH_ROWS {
        return None;
    }
    let rows: Vec<&str> = if raw_rows.iter().all(|r| r.starts_with("│ ")) {
        raw_rows
            .iter()
            .filter_map(|r| r.strip_prefix("│ "))
            .collect()
    } else if raw_rows.iter().any(|r| r.starts_with('│')) {
        return None;
    } else {
        raw_rows
    };
    let squeeze = |s: &str| s.split_whitespace().collect::<String>();
    let (_, warn_end, warn_rows) = next_block(lines, path_end)?;
    if !squeeze(&warn_rows.join(" ")).starts_with("Filesherecanruncodewithoutasking") {
        return None;
    }
    let (_, opt_end, opt_rows) = next_block(lines, warn_end)?;
    if opt_rows.len() != 2 {
        return None;
    }
    let no_pointed = option_pointed(opt_rows[0], "No, exit")?;
    let yes_pointed = option_pointed(opt_rows[1], "Yes, I trust this folder")?;
    if no_pointed == yes_pointed {
        return None;
    }
    let (_, footer_end, footer_rows) = next_block(lines, opt_end)?;
    let footer = squeeze(&footer_rows.join(" ")).to_lowercase();
    if footer != "entertoconfirm·esctocancel" {
        return None;
    }
    if lines[footer_end..]
        .iter()
        .any(|l| !l.plain.trim().is_empty())
    {
        return None;
    }
    let (dir, spellings) = path_spellings(&rows);
    Some(TrustDialog {
        dir,
        spellings,
        yes_pointed,
    })
}

/// The folder-trust dialog `agent` shows on a directory it has not been told to trust, with the
/// directory it names. `None` for any other screen, and for a dialog that names no directory:
/// what cannot be checked is not answered. `Generic` is never read.
///
/// The older format (Claude Code <= 2.1.352 and agy) requires both the dialog's own question and
/// the `Accessing workspace:` line it puts above the directory. For Claude Code 2.1.353+,
/// `claude_trust_dialog_new` requires the full dialog structure instead.
pub fn trust_dialog(agent: Agent, screen: &PaneScreen) -> Option<TrustDialog> {
    let question = match agent {
        Agent::Claude => "Is this a project you created or one you trust",
        Agent::Agy => "Do you trust the contents of this project",
        Agent::Generic => return None,
    };
    let lines: Vec<Line> = screen
        .text
        .lines()
        .map(|raw| Line {
            plain: strip_escapes(raw),
            raw: raw.to_string(),
        })
        .collect();
    let plain: Vec<&str> = lines.iter().map(|l| l.plain.as_str()).collect();
    // The agent wraps its own text in a narrow pane as it does the path, so the question is looked
    // for across lines with the whitespace left out.
    let squeeze = |s: &str| s.split_whitespace().collect::<String>();
    if squeeze(&plain.join(" ")).contains(&squeeze(question))
        && let Some(at) = plain
            .iter()
            .position(|l| l.trim() == "Accessing workspace:")
    {
        // A long path is wrapped by the agent's own layout, which `capture-pane -J` cannot join, so
        // the path is the run of rows up to the next blank one. More rows than `MAX_PATH_ROWS` is
        // not read: it cannot be told which directory that is.
        let rows: Vec<&str> = plain[at + 1..]
            .iter()
            .map(|l| l.trim())
            .skip_while(|l| l.is_empty())
            .take_while(|l| !l.is_empty())
            .collect();
        if rows.is_empty() || rows.len() > MAX_PATH_ROWS {
            return None;
        }
        let (dir, spellings) = path_spellings(&rows);
        let yes_pointed = plain.iter().any(|l| {
            let line = l.trim();
            (line.starts_with('❯') || line.starts_with('>'))
                && line.contains("Yes, I trust this folder")
        });
        return Some(TrustDialog {
            dir,
            spellings,
            yes_pointed,
        });
    }
    if agent == Agent::Claude {
        return claude_trust_dialog_new(&lines);
    }
    None
}

/// What the agent's screen says it is doing. `Generic` is `Idle` without looking: nothing is
/// known of how its screen reads, and it is how the wake behaved before it looked at all.
pub fn pane_state(agent: Agent, screen: &PaneScreen) -> PaneState {
    read_pane(agent, screen).state
}

/// Does the input box hold the line and nothing else? Whitespace is ignored because a line
/// the box is too narrow for is wrapped at a space that was not in it. Anything more in the
/// box is someone else's typing that the line has been appended to, and Enter would send both.
pub(super) fn shows_typed_line(agent: Agent, screen: &PaneScreen, line: &str) -> bool {
    let squeeze = |s: &str| s.split_whitespace().collect::<String>();
    let reading = read_pane(agent, screen);
    reading.state == PaneState::Typing && squeeze(&reading.typed) == squeeze(line)
}

/// How the built-in tmux wake reads `agent`'s pane before typing. `None` for `Generic`:
/// nothing is known of how its screen reads, so it is typed into without looking.
pub fn look_before_typing(agent: Agent) -> Option<LookBeforeTyping> {
    if agent == Agent::Generic {
        return None;
    }
    Some(LookBeforeTyping {
        may_type: Box::new(move |screen| match pane_state(agent, screen) {
            PaneState::Idle => Ok(()),
            state => Err(NotTyped {
                why: state.why_not_typed(),
                keep_screen: state == PaneState::Unknown,
            }),
        }),
        holds_just: Box::new(move |screen, line| shows_typed_line(agent, screen, line)),
    })
}

/// Permission (a yes/no-shaped tool approval) or Choice (any other numbered list).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PromptKind {
    Permission,
    Choice,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptOption {
    /// A single digit ("1".."9").
    pub key: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanePrompt {
    /// Permission (a yes/no-shaped tool approval) or Choice (any other numbered list).
    pub kind: PromptKind,
    /// The question line as drawn, e.g. "Do you want to proceed?", "Which tea do you prefer?".
    pub question: Option<String>,
    /// For a permission prompt: up to 3 non-blank lines between the prompt's top rule and the
    /// question (e.g. "Bash command", "touch probe.txt"), without `Tip:` lines. Empty otherwise allowed.
    pub detail: Vec<String>,
    /// The options a press may answer, in screen order. Empty when they cannot be read reliably.
    pub options: Vec<PromptOption>,
    /// A fingerprint of what is on screen: a short digest of kind, question, detail and *every*
    /// numbered option label (including the ones left out of `options`) and which one is pointed.
    pub id: String,
}

/// Why a key is not sent to a prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptRefusal {
    /// No prompt on screen now, or not the one the board saw.
    Gone,
    /// The key is not one of the prompt's options.
    NotAnOption,
    /// The prompt's options could not be read.
    Unreadable,
}

fn is_typing_option(label: &str) -> bool {
    let lower = label.trim().to_lowercase();
    lower.starts_with("type something")
        || lower.starts_with("write-in")
        || lower.starts_with("chat about this")
}

#[derive(Debug, Clone)]
struct RawOption {
    line_idx: usize,
    pointed: bool,
    number: usize,
    label: String,
    has_checkbox: bool,
}

fn parse_option_line(line: &str) -> Option<(bool, usize, String, bool)> {
    let trimmed = line.trim_start();
    let (pointed, rest) = if let Some(after) = trimmed.strip_prefix(['❯', '>', '›']) {
        (true, after.trim_start())
    } else {
        (false, trimmed)
    };
    let digits_len = rest.chars().take_while(|c| c.is_ascii_digit()).count();
    // Agent output is not trusted: a long run of digits is not an option number, and would
    // overflow the arithmetic below.
    if digits_len == 0 || digits_len > 3 {
        return None;
    }
    let num_str = &rest[..digits_len];
    let after_num = &rest[digits_len..];
    let after_delim = after_num.strip_prefix(['.', ')'])?;
    if !after_delim.is_empty() && !after_delim.starts_with(char::is_whitespace) {
        return None;
    }
    let number: usize = num_str.parse().ok()?;
    let label = after_delim.trim().to_string();
    let has_checkbox = line.contains('☐')
        || line.contains('☒')
        || line.contains("[ ]")
        || line.contains("[x]")
        || line.contains("[X]");
    Some((pointed, number, label, has_checkbox))
}

fn cut_line(line: &str) -> String {
    let mut chars = line.chars();
    let cut: String = chars.by_ref().take(LAST_LINE_CHARS).collect();
    if chars.next().is_some() {
        format!("{}…", cut.trim_end())
    } else {
        cut
    }
}

/// The question a session asks in its terminal alone (a permission prompt, a numbered choice
/// list), as far as the screen tells it. `None` unless the screen is asking, and for the
/// folder-trust dialog, which is answered elsewhere. Options that cannot be read reliably (a
/// pane cut short, a multi-select list) leave `options` empty: what was not read is not
/// offered as an answer.
pub fn pane_prompt(agent: Agent, screen: &PaneScreen) -> Option<PanePrompt> {
    if agent == Agent::Generic
        || pane_state(agent, screen) != PaneState::Asking
        || trust_dialog(agent, screen).is_some()
    {
        return None;
    }
    let lines: Vec<Line> = screen
        .text
        .lines()
        .map(|raw| Line {
            plain: strip_escapes(raw),
            raw: raw.to_string(),
        })
        .collect();
    let input = input_box(agent, &lines);
    let start_idx = input.as_ref().map_or(0, |b| b.bottom + 1);
    let search_lines = &lines[start_idx..];

    let mut candidates: Vec<RawOption> = Vec::new();
    for (idx, line) in search_lines.iter().enumerate() {
        if let Some((pointed, number, label, has_checkbox)) = parse_option_line(&line.plain) {
            candidates.push(RawOption {
                line_idx: idx,
                pointed,
                number,
                label,
                has_checkbox,
            });
        }
    }
    let last = candidates.last()?;
    let mut block = vec![last.clone()];
    let mut prev_num = last.number;
    let mut prev_idx = last.line_idx;

    for cand in candidates.iter().rev().skip(1) {
        if cand.line_idx >= prev_idx {
            continue;
        }
        let between_valid = search_lines[cand.line_idx + 1..prev_idx].iter().all(|l| {
            let plain = l.plain.trim();
            plain.is_empty()
                || is_border(plain)
                || l.plain.chars().take_while(|c| c.is_whitespace()).count() >= 2
        });
        if !between_valid {
            break;
        }
        if cand.number + 1 == prev_num {
            block.push(cand.clone());
            prev_num = cand.number;
            prev_idx = cand.line_idx;
            if cand.number == 1 {
                break;
            }
        } else {
            break;
        }
    }
    block.reverse();

    let first_opt_idx = block[0].line_idx;
    let mut question = None;
    let mut q_idx = None;
    for (i, line) in search_lines[..first_opt_idx].iter().enumerate().rev() {
        let plain = line.plain.trim();
        if plain.is_empty()
            || is_key_hint(plain)
            || plain.starts_with('☐')
            || plain.starts_with('☒')
        {
            continue;
        }
        if is_border(plain) {
            break;
        }
        let q_text = plain.strip_prefix("? ").unwrap_or(plain).trim();
        question = Some(cut_line(q_text));
        q_idx = Some(i);
        break;
    }

    let first_yes = block.first().is_some_and(|o| o.label.starts_with("Yes"));
    let last_no = block.last().is_some_and(|o| o.label.starts_with("No"));
    let kind = if first_yes && last_no {
        PromptKind::Permission
    } else {
        PromptKind::Choice
    };

    let detail = if kind == PromptKind::Permission {
        if let Some(qi) = q_idx {
            let top_rule = search_lines[..qi]
                .iter()
                .enumerate()
                .rposition(|(_, l)| is_border(&l.plain));
            if let Some(ti) = top_rule {
                search_lines[ti + 1..qi]
                    .iter()
                    .map(|l| l.plain.trim())
                    .filter(|s| !s.is_empty() && !s.starts_with("Tip:"))
                    .take(3)
                    .map(cut_line)
                    .collect()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    let has_at_least_two = block.len() >= 2;
    let numbers_sequential = block.first().is_some_and(|o| o.number == 1)
        && block.windows(2).all(|w| w[1].number == w[0].number + 1);
    let exactly_one_pointed = block.iter().filter(|o| o.pointed).count() == 1;
    let has_question = question.is_some();
    let has_multi_select = block.iter().any(|o| o.has_checkbox);

    let is_reliable = has_at_least_two
        && numbers_sequential
        && exactly_one_pointed
        && has_question
        && !has_multi_select
        // One key per option: an option numbered 10 would be typed as `1` then `0`, and the `1`
        // alone already answers.
        && block.iter().all(|o| o.number <= 9);

    let options = if is_reliable {
        block
            .iter()
            .filter(|o| !is_typing_option(&o.label))
            .map(|o| PromptOption {
                key: o.number.to_string(),
                label: o.label.clone(),
            })
            .collect()
    } else {
        Vec::new()
    };

    let mut fingerprint = String::new();
    fingerprint.push_str(match kind {
        PromptKind::Permission => "permission\n",
        PromptKind::Choice => "choice\n",
    });
    fingerprint.push_str(question.as_deref().unwrap_or(""));
    fingerprint.push('\n');
    for d in &detail {
        fingerprint.push_str(d);
        fingerprint.push('\n');
    }
    fingerprint.push_str("---\n");
    for opt in &block {
        fingerprint.push_str(if opt.pointed { ">" } else { " " });
        fingerprint.push_str(&opt.number.to_string());
        fingerprint.push(':');
        fingerprint.push_str(&opt.label);
        fingerprint.push('\n');
    }
    let id = crate::kernel::identity::short_digest(&fingerprint);

    Some(PanePrompt {
        kind,
        question,
        detail,
        options,
        id,
    })
}

/// Whether `key` may be sent to answer the prompt the board saw as `seen_id`, on this screen.
pub fn prompt_answerable(
    agent: Agent,
    screen: &PaneScreen,
    seen_id: &str,
    key: &str,
) -> Result<(), PromptRefusal> {
    let Some(prompt) = pane_prompt(agent, screen) else {
        return Err(PromptRefusal::Gone);
    };
    if prompt.id != seen_id {
        return Err(PromptRefusal::Gone);
    }
    if prompt.options.is_empty() {
        return Err(PromptRefusal::Unreadable);
    }
    if !prompt.options.iter().any(|opt| opt.key == key) {
        return Err(PromptRefusal::NotAnOption);
    }
    Ok(())
}

/// Whether the text after `glyph` inside a Claude Code input box is drawn as a prompt suggestion.
///
/// Earlier Claude Code draws every character faint (`\x1b[2m`). Claude Code 2.1.358 draws the
/// first character under the cursor with reverse video (`\x1b[7m`) and every following
/// non-whitespace character faint (`\x1b[0;2m`). At least one faint character is required so a
/// lone character under a reverse cursor is never mistaken for a suggestion. `raw` may hold
/// several box rows joined by `\n`, carrying SGR state across rows.
fn claude_suggestion_after_glyph(raw: &str, glyph: char) -> bool {
    let mut faint = false;
    let mut reverse = false;
    let mut past_glyph = false;
    let mut seen_any = false;
    let mut seen_faint = false;
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() != Some(&'[') {
                continue;
            }
            chars.next();
            let mut params = String::new();
            let mut last = ' ';
            for c in chars.by_ref() {
                last = c;
                if ('@'..='~').contains(&c) {
                    break;
                }
                params.push(c);
            }
            if last == 'm' {
                let mut parts = params.split(';');
                while let Some(p) = parts.next() {
                    match p {
                        "" | "0" => {
                            faint = false;
                            reverse = false;
                        }
                        "22" => faint = false,
                        "2" => faint = true,
                        "27" => reverse = false,
                        "7" => reverse = true,
                        "38" | "48" => {
                            let skip = if parts.next() == Some("2") { 3 } else { 1 };
                            for _ in 0..skip {
                                parts.next();
                            }
                        }
                        _ => {}
                    }
                }
            }
            continue;
        }
        if !past_glyph {
            past_glyph = c == glyph;
        } else if !c.is_whitespace() {
            if !seen_any {
                seen_any = true;
                if faint {
                    seen_faint = true;
                } else if !reverse {
                    return false;
                }
            } else if faint {
                seen_faint = true;
            } else {
                return false;
            }
        }
    }
    seen_any && seen_faint
}

/// Whether `plain` above a Claude Code input box shows a previous turn (a user prompt, a reply
/// or tool marker, or a completed-turn summary line) rather than only the fresh-session banner.
fn claude_has_turn_above(above: &[Line]) -> bool {
    above.iter().any(|l| {
        let trimmed = l.plain.trim_start();
        trimmed.starts_with('⏺')
            || trimmed.starts_with("❯ ")
            || trimmed.starts_with("❯\u{a0}")
            || trimmed.chars().next().is_some_and(|c| "✻✽✶✳✢".contains(c))
                && (trimmed.contains(" for ") || trimmed.contains(" · done"))
    })
}

/// Whether `text` matches the example command Claude Code draws in an empty fresh-session box
/// (`Try "how do I log an error?"` or a narrow cut ending in `…`).
fn claude_example_command(text: &str) -> bool {
    text.starts_with("Try \"")
        && (text.ends_with('"') || text.ends_with('…') || text.ends_with("…\""))
}

/// The column right after `❯` and its following spaces on a prompt row, where Claude Code parks
/// the cursor over a suggestion.
fn claude_prompt_start_col(plain: &str) -> Option<u32> {
    let mut chars = plain.chars();
    let mut col = 0u32;
    let mut found_glyph = false;
    for c in chars.by_ref() {
        if c == '❯' {
            col += 1;
            found_glyph = true;
            break;
        }
        if !c.is_whitespace() {
            return None;
        }
        col += 1;
    }
    if !found_glyph {
        return None;
    }
    for c in chars {
        if c.is_whitespace() {
            col += 1;
        } else {
            break;
        }
    }
    Some(col)
}

/// The next prompt Claude Code suggests faintly inside an idle input box, or `None` when absent
/// or uncertain. Does not affect `pane_state` (wake safety).
///
/// Rejects non-Claude agents, tmux copy mode, the ctrl+o transcript view, menus/questions,
/// running turns, multi-line boxes (which could hold ambiguous wraps), truncated suggestions
/// ending in `…`, fresh-session example commands, and any text that is not drawn as a faint
/// suggestion.
pub fn prompt_suggestion(agent: Agent, screen: &PaneScreen) -> Option<String> {
    if agent != Agent::Claude || screen.in_mode {
        return None;
    }
    let lines: Vec<Line> = screen
        .text
        .lines()
        .map(|raw| Line {
            plain: strip_escapes(raw),
            raw: raw.to_string(),
        })
        .collect();
    let bottom_line = lines.iter().rev().find(|l| !l.plain.trim().is_empty());
    if bottom_line.is_some_and(|l| claude_transcript_footer(&l.plain)) {
        return None;
    }
    let input = input_box(Agent::Claude, &lines)?;
    let pointed_from = input.bottom + 1;
    let asking = lines.iter().enumerate().any(|(row, l)| {
        let lower = l.plain.to_lowercase();
        (row >= pointed_from && is_pointed_option(&l.plain))
            || ASKING_HINTS.iter().any(|h| lower.contains(h))
            || CLAUDE_ASKING_HINTS.iter().any(|h| lower.contains(h))
    });
    if asking || claude_turn_running(&lines, &input) {
        return None;
    }
    // Fail closed on multi-row input boxes so wrapped lines are never joined ambiguously.
    if lines[input.top + 2..input.bottom]
        .iter()
        .any(|l| !l.plain.trim().is_empty())
    {
        return None;
    }
    let first = lines.get(input.top + 1)?;
    if screen.cursor_y as usize == input.top + 1 {
        let start_col = claude_prompt_start_col(&first.plain)?;
        if screen.cursor_x != start_col {
            return None;
        }
    }
    if !claude_suggestion_after_glyph(&first.raw, '❯') {
        return None;
    }
    let text = first
        .plain
        .trim_start()
        .trim_start_matches('❯')
        .trim()
        .to_string();
    if text.is_empty() || text.ends_with('…') || claude_example_command(&text) {
        return None;
    }
    if !claude_has_turn_above(&lines[..input.top]) {
        return None;
    }
    Some(text)
}

#[cfg(test)]
mod tests;
