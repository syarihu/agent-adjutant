//! No real repository, tracker key or host is named in what ships, with the scanners that check it.

use crate::kernel::prompts::*;

#[test]
fn the_procedures_name_no_repository_but_this_one() {
    // The prompts ship inside the binary, so anything left over from where they grew up
    // would be published with it.
    for prompt in &PROMPTS {
        let text = prompt.raw_content.to_lowercase();
        for stray in ["dotfiles", "taskhub", "syarihu"] {
            assert!(
                !text.contains(stray),
                "{} still mentions {stray}",
                prompt.name
            );
        }
    }
}

/// Placeholder identifiers the procedures are allowed to use as examples.
///
/// The checks below are shaped as "does this match the placeholder vocabulary" rather
/// than "is this one of the names known to be private". A denylist only catches what
/// someone already thought of — and it would have to spell the private names out in a
/// file that gets published, which is the problem it exists to solve. A whitelist of
/// made-up values catches the leak nobody predicted.
///
/// **A value only belongs here once it has been checked against the real config it is
/// standing in for.** The first version of this list was written from what the
/// procedures already contained, and three of the entries turned out to be live tracker
/// keys — so the guard was certifying exactly the values it existed to catch. A
/// whitelist assembled from the thing it is auditing audits nothing.
const PLACEHOLDER_KEYS: [&str; 7] = ["ALPHA", "BETA", "GAMMA", "WID", "ABC", "XYZ", "WEB"];

/// Words that wear a tracker key's shape without being one.
///
/// `UTF-8` is a run of capitals, a hyphen and a digit, which is exactly what `ABC-819`
/// is; nothing about the text can tell them apart. So the rule keeps its shape and the
/// exceptions are named here — and an entry earns its place the same way a placeholder
/// does, by being checked against the real config it is *not* standing in for. Adding a
/// word here because a test went red is how the guard stops guarding.
/// `UTF-8` is an encoding, `FNV-1a` a hash, `KEY-123` is this file describing the
/// shape it looks for, and `ERROR` is Antigravity's `Stop` hook `terminationReason` value.
const NOT_TRACKER_KEYS: [&str; 4] = ["UTF", "FNV", "KEY", "ERROR"];

fn is_a_key(candidate: &str) -> bool {
    !NOT_TRACKER_KEYS.contains(&candidate)
}

#[test]
fn the_key_scan_reads_both_shapes_a_key_is_written_in() {
    assert_eq!(
        issue_keys_in(r#"担当は ALPHA-233 です"#),
        vec!["ALPHA".to_string()]
    );
    // Bare, in value position — the shape a key is written in inside a config example,
    // and the one that used to go uninspected.
    assert_eq!(
        issue_keys_in(r#""issueKeys": { "example/team-app": "ALPHA" }"#),
        vec!["ALPHA".to_string()]
    );
    assert_eq!(
        issue_keys_in(r#""project": "ABC", "cloudId": "example.atlassian.net""#),
        vec!["ABC".to_string()]
    );
    // Prose capitals are not keys: only the right hand side of a colon is inspected.
    assert!(issue_keys_in("MCP と CLI の話です").is_empty());
    // The value on the next line is ordinary JSON formatting, and used to slip past.
    assert_eq!(
        issue_keys_in("\"project\":\n  \"ABC\""),
        vec!["ABC".to_string()]
    );
}

#[test]
fn every_issue_key_in_the_procedures_is_a_made_up_one() {
    // The guard has to be looking at something. A scan that finds nothing passes for
    // the same reason a scan that finds only placeholders does, and the audit this
    // came from was about exactly that kind of quiet agreement.
    let all: Vec<String> = PROMPTS
        .iter()
        .flat_map(|p| issue_keys_in(p.raw_content))
        .collect();
    assert!(all.len() >= 4, "the key scan found almost nothing: {all:?}");

    for prompt in &PROMPTS {
        for key in issue_keys_in(prompt.raw_content) {
            assert!(
                PLACEHOLDER_KEYS.contains(&key.as_str()),
                "{} uses the tracker key {key}, which is not one of {PLACEHOLDER_KEYS:?} \
                 — if it names a real project it must not ship",
                prompt.name
            );
        }
    }
}

/// The same rule, applied to everything that ships rather than to the procedures alone.
///
/// The guard above was written when the leak found was in the procedures, and it was
/// scoped to them — so the *source* kept carrying live tracker keys (`APP`, `SEASONAL`,
/// and issue numbers under them) in fixtures and doc comments for as long as the
/// procedures were clean, and the clean procedures were read as the whole answer. What
/// ships is the repository, so the repository is what gets read.
#[test]
fn nothing_that_ships_names_a_real_tracker_key() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut checked = 0usize;
    for path in shipped_files(root) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        checked += 1;
        for key in issue_keys_in(&text).into_iter().filter(|k| is_a_key(k)) {
            assert!(
                PLACEHOLDER_KEYS.contains(&key.as_str()),
                "{} uses the tracker key {key}, which is not one of {PLACEHOLDER_KEYS:?} \
                 — if it names a real project it must not ship",
                path.display()
            );
        }
        for host in tracker_hosts_in(&text) {
            assert!(
                host.starts_with("example."),
                "{} names the tracker site {host} — a real site must not ship",
                path.display()
            );
        }
    }
    // A sweep that walked nothing would pass for the same reason a clean one does.
    assert!(checked > 10, "only {checked} files were read");
}

/// Every text file the repository publishes: sources, tests, procedures, the example
/// config, the READMEs. Not `target`, not `.git`.
fn shipped_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let Ok(read) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in read.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "target" {
            continue;
        }
        if path.is_dir() {
            out.extend(shipped_files(&path));
        } else if matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("rs" | "md" | "json" | "toml" | "sh" | "yml" | "yaml")
        ) {
            out.push(path);
        }
    }
    out
}

#[test]
fn a_host_named_right_after_japanese_text_is_found_rather_than_a_panic() {
    // The procedures used to be Japanese, and the sweep still reads files that are.
    // Taking a byte index from `rfind` and adding one landed inside a multi-byte
    // character and panicked — so the guard crashed on exactly the input it exists to
    // inspect.
    assert_eq!(
        tracker_hosts_in("課題はexample.atlassian.net にあります"),
        vec!["example.atlassian.net"]
    );
    // Assembled rather than written out. A literal here would be a hostname shipping in
    // the repository, and whether it belongs to anybody cannot be checked — every name
    // under `atlassian.net` resolves, so DNS answers yes to made-up ones too. The sweep
    // over the whole tree would flag it, and it would be right to.
    let elsewhere = format!("somewhere-else{}", ".atlassian.net");
    assert_eq!(
        tracker_hosts_in(&format!("サイトは`{elsewhere}`です")),
        vec![elsewhere.clone()]
    );
    assert!(!elsewhere.starts_with("example."), "{elsewhere}");
    assert!(tracker_hosts_in("日本語だけです").is_empty());
    // The suffix on its own is a description of the shape, not a site.
    assert!(tracker_hosts_in("the marker is `.atlassian.` here").is_empty());
}

#[test]
fn every_tracker_host_in_the_procedures_is_a_made_up_one() {
    for prompt in &PROMPTS {
        for host in tracker_hosts_in(prompt.raw_content) {
            assert!(
                host.starts_with("example."),
                "{} names the tracker site {host} — a real site must not ship",
                prompt.name
            );
        }
    }
}

/// Every tracker key in the text: the `KEY-123` shapes, and the bare keys.
///
/// A key does not have to be attached to a number to be a real project. `"project":
/// "WID"` and an `issueKeys` map are where a key is written on its own, and those are
/// exactly the places a real one gets pasted in from a working config — but looking
/// only for `KEY-123` meant a bare key was never inspected at all.
fn issue_keys_in(text: &str) -> Vec<String> {
    let mut found = numbered_issue_keys_in(text);
    found.extend(bare_issue_keys_in(text));
    found.sort();
    found.dedup();
    found
}

/// Uppercase tokens written as a JSON string *value* — `: "ALPHA"`. Value position is
/// what makes this narrow enough to be useful: prose is full of capitals, but the right
/// hand side of a colon inside a config example is where a project key lives.
fn bare_issue_keys_in(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b':' {
            i += 1;
            continue;
        }
        i += 1;
        // Every JSON whitespace, not just the two that fit on one line: `"project":`
        // with its value on the next line is ordinary formatting, and stopping at the
        // newline made the guard skip exactly the case a real config is written in.
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r') {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'"' {
            continue;
        }
        i += 1;
        let start = i;
        while i < bytes.len() && bytes[i] != b'"' && bytes[i] != b'\n' {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'"' {
            continue;
        }
        let value = &text[start..i];
        i += 1;
        // `ABC-819` in value position is the same key as `ABC` — take the key half, so
        // one entry in the placeholder list covers both spellings.
        let key = value.split('-').next().unwrap_or(value);
        if key.len() >= 2 && key.chars().all(|c| c.is_ascii_uppercase()) {
            found.push(key.to_string());
        }
    }
    found
}

/// Every `KEY-123` shape in the text, as its key half.
fn numbered_issue_keys_in(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_uppercase() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i].is_ascii_uppercase() {
            i += 1;
        }
        let key: String = chars[start..i].iter().collect();
        // A key is two or more capitals followed by `-` and a digit. Shorter runs are
        // ordinary capitals, and a `-` with no digit after it is a hyphenated word.
        let is_issue_id = key.len() >= 2
            && chars.get(i) == Some(&'-')
            && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit());
        if is_issue_id {
            found.push(key);
        }
    }
    found.sort();
    found.dedup();
    found
}

/// Every hostname in the text that belongs to a hosted issue tracker.
///
/// Walks bytes, not chars. A hostname is ASCII, so scanning back over ASCII host bytes
/// and stopping at the first byte that is not one lands on a char boundary by
/// construction — where taking `rfind`'s index and adding one does not, and panicked on
/// the first Japanese character before a hostname. The procedures are written in
/// Japanese, so that is the case this guard is *for*: it would have crashed instead of
/// reporting the leak it exists to catch.
fn tracker_hosts_in(text: &str) -> Vec<String> {
    fn is_host_byte(b: u8) -> bool {
        b.is_ascii_alphanumeric() || b == b'.' || b == b'-'
    }
    let lower = text.to_lowercase();
    let bytes = lower.as_bytes();
    let mut found = Vec::new();
    for marker in [".atlassian.", ".linear.", ".jira."] {
        let mut from = 0;
        while let Some(offset) = lower[from..].find(marker) {
            let at = from + offset;
            let mut start = at;
            while start > 0 && is_host_byte(bytes[start - 1]) {
                start -= 1;
            }
            let mut end = at + marker.len();
            while end < bytes.len() && bytes[end].is_ascii_alphanumeric() {
                end += 1;
            }
            // A hostname has something in front of the marker and something after it.
            // `".atlassian."` written on its own is a suffix being *described* — this
            // file describes it a few lines up — and reporting that as a site names
            // nobody while making the guard cry wolf about itself.
            if start < at && end > at + marker.len() {
                found.push(lower[start..end].to_string());
            }
            from = at + marker.len();
        }
    }
    found.sort();
    found.dedup();
    found
}
