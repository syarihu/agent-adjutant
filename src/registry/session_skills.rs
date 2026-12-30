//! Reading the skills listed in a Claude Code session's conversation log.
//!
//! Claude Code records the session's available skills as `attachment` lines with
//! `attachment.type == "skill_listing"`. Only skill names and the first line of each description
//! are returned; paths, digests, and skill bodies are never exposed.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use super::model::Recorded;
use super::store::{locate_session, read_agent_session};
use super::valid_session_id;

/// Maximum bytes scanned from a single transcript file (split into head + tail when larger).
const MAX_SCAN_BYTES: u64 = 16 * 1024 * 1024;
const HEAD_SCAN_BYTES: u64 = 8 * 1024 * 1024;
const TAIL_SCAN_BYTES: u64 = 8 * 1024 * 1024;

/// Maximum length of one JSONL line we attempt to parse.
const MAX_LINE_BYTES: usize = 1024 * 1024;

/// Maximum number of skills returned for one session.
const MAX_SKILLS: usize = 500;

/// Maximum length of a skill name in Unicode scalar values.
const MAX_NAME_CHARS: usize = 128;

/// Maximum length of a skill description's first line in Unicode scalar values.
const MAX_DESC_CHARS: usize = 240;

/// Soft wall-clock deadline for locating and scanning one session transcript.
const MAX_SCAN_DURATION: Duration = Duration::from_millis(500);

/// One skill available in a Claude Code session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SkillEntry {
    pub name: String,
    pub description: String,
}

/// Read the skills listed in Claude Code session `session_id`'s conversation log.
///
/// Refuses an invalid session id before touching disk. Returns an empty list when the session has
/// no row, belongs to another agent, has no readable `config_dir`, has no matching transcript file,
/// or contains no parseable `skill_listing` attachment.
pub fn session_skills(root: &Path, session_id: &str) -> Result<Vec<SkillEntry>, String> {
    if !valid_session_id(session_id) {
        return Err(format!("not a usable session id: {session_id:?}"));
    }
    let Some(dir) = locate_session(root, session_id)? else {
        return Ok(Vec::new());
    };
    let Recorded::Found(row) = read_agent_session(&dir.row(session_id)) else {
        return Ok(Vec::new());
    };
    if row.agent.as_deref() != Some("claude") {
        return Ok(Vec::new());
    }
    let Some(config_dir) = row
        .config_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Ok(Vec::new());
    };
    let deadline = Instant::now() + MAX_SCAN_DURATION;
    let Some(transcript) = find_claude_transcript(Path::new(config_dir), session_id, deadline)
    else {
        return Ok(Vec::new());
    };
    Ok(read_skills_from_transcript_until(
        &transcript,
        Some(deadline),
    ))
}

/// Locate `<config_dir>/projects/<project>/<session_id>.jsonl` without assuming how Claude Code
/// encodes project directory names (which also handles symlinked paths such as `/tmp`).
fn find_claude_transcript(
    config_dir: &Path,
    session_id: &str,
    deadline: Instant,
) -> Option<PathBuf> {
    let projects = config_dir.join("projects");
    let entries = std::fs::read_dir(projects).ok()?;
    let file_name = format!("{session_id}.jsonl");
    for entry in entries.flatten() {
        if Instant::now() >= deadline {
            return None;
        }
        let candidate = entry.path().join(&file_name);
        // Reject FIFOs, devices, or directories so opening cannot block.
        if std::fs::metadata(&candidate)
            .map(|m| m.is_file())
            .unwrap_or(false)
        {
            return Some(candidate);
        }
    }
    None
}

/// Read `skill_listing` attachments from a JSONL transcript with bounded memory, byte, and time
/// limits. When the file exceeds `MAX_SCAN_BYTES`, scans the tail first (for the newest listings)
/// and then the head (for the initial listing) if the tail did not already contain an `isInitial`
/// listing and time remains.
pub(crate) fn read_skills_from_transcript_until(
    path: &Path,
    deadline: Option<Instant>,
) -> Vec<SkillEntry> {
    let Ok(meta) = std::fs::metadata(path) else {
        return Vec::new();
    };
    if !meta.is_file() {
        return Vec::new();
    }
    let Ok(mut file) = File::open(path) else {
        return Vec::new();
    };
    // Re-check on the opened handle in case the path changed between metadata and open.
    let Ok(open_meta) = file.metadata() else {
        return Vec::new();
    };
    if !open_meta.is_file() {
        return Vec::new();
    }
    let len = open_meta.len();

    let mut order: Vec<String> = Vec::new();
    let mut descriptions: BTreeMap<String, String> = BTreeMap::new();

    if len <= MAX_SCAN_BYTES {
        scan_reader(
            BufReader::new(file.take(MAX_SCAN_BYTES)),
            false,
            deadline,
            &mut order,
            &mut descriptions,
        );
    } else {
        let tail_start = len.saturating_sub(TAIL_SCAN_BYTES).max(HEAD_SCAN_BYTES);
        let mut tail_order: Vec<String> = Vec::new();
        let mut tail_descriptions: BTreeMap<String, String> = BTreeMap::new();
        let tail_outcome =
            if !deadline_reached(deadline) && file.seek(SeekFrom::Start(tail_start)).is_ok() {
                scan_reader(
                    BufReader::new((&file).take(len - tail_start)),
                    tail_start > 0,
                    deadline,
                    &mut tail_order,
                    &mut tail_descriptions,
                )
            } else {
                ScanOutcome {
                    saw_initial: false,
                    timed_out: true,
                }
            };

        if tail_outcome.saw_initial {
            order = tail_order;
            descriptions = tail_descriptions;
        } else {
            if !tail_outcome.timed_out
                && !deadline_reached(deadline)
                && file.seek(SeekFrom::Start(0)).is_ok()
            {
                scan_reader(
                    BufReader::new(file.take(HEAD_SCAN_BYTES)),
                    false,
                    deadline,
                    &mut order,
                    &mut descriptions,
                );
            }
            for name in tail_order {
                let desc = tail_descriptions.remove(&name).unwrap_or_default();
                merge_skill_entry(&mut order, &mut descriptions, name, desc);
            }
        }
    }

    order
        .into_iter()
        .take(MAX_SKILLS)
        .map(|name| {
            let description = descriptions.remove(&name).unwrap_or_default();
            SkillEntry { name, description }
        })
        .collect()
}

struct ScanOutcome {
    saw_initial: bool,
    timed_out: bool,
}

fn deadline_reached(deadline: Option<Instant>) -> bool {
    deadline.is_some_and(|d| Instant::now() >= d)
}

/// Stream lines from `reader`, skipping any line that does not mention `"skill_listing"` before
/// attempting JSON parsing. When `skip_first` is true (tail slice mid-line), discards the first
/// partial line.
fn scan_reader<R: BufRead>(
    mut reader: R,
    skip_first: bool,
    deadline: Option<Instant>,
    order: &mut Vec<String>,
    descriptions: &mut BTreeMap<String, String>,
) -> ScanOutcome {
    let mut buf = Vec::new();
    let mut first = true;
    let mut outcome = ScanOutcome {
        saw_initial: false,
        timed_out: false,
    };
    loop {
        if deadline_reached(deadline) {
            outcome.timed_out = true;
            break;
        }
        buf.clear();
        let Ok(read) = read_bounded_line(&mut reader, &mut buf, MAX_LINE_BYTES) else {
            break;
        };
        if read == 0 {
            break;
        }
        if first && skip_first {
            first = false;
            continue;
        }
        first = false;
        if buf.len() > MAX_LINE_BYTES {
            continue;
        }
        let Ok(line) = std::str::from_utf8(&buf) else {
            continue;
        };
        if !line.contains("skill_listing") {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if apply_skill_listing(&value, order, descriptions) {
            outcome.saw_initial = true;
        }
    }
    outcome
}

/// Read up to `limit + 1` bytes through the next `\n`. If a line exceeds `limit`, drains until
/// `\n` or EOF so the next iteration starts cleanly at a line boundary, and leaves `buf.len() > limit`
/// to signal the caller to skip it.
fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    limit: usize,
) -> std::io::Result<usize> {
    let mut total = 0usize;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(total);
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            let chunk = &available[..=pos];
            let chunk_len = chunk.len();
            total += chunk_len;
            if buf.len() <= limit {
                let keep = (limit + 1).saturating_sub(buf.len()).min(chunk_len);
                buf.extend_from_slice(&chunk[..keep]);
            }
            reader.consume(chunk_len);
            return Ok(total);
        }
        let len = available.len();
        total += len;
        if buf.len() <= limit {
            let keep = (limit + 1).saturating_sub(buf.len()).min(len);
            buf.extend_from_slice(&available[..keep]);
        }
        reader.consume(len);
    }
}

/// Parse one JSONL record and merge its `skill_listing` attachment into `(order, descriptions)`.
///
/// Records with `isInitial == true` replace the previous list (e.g. a fresh session listing),
/// while `isInitial == false` (or omitted) merges incremental additions/updates by skill name.
/// Returns `true` when an `isInitial == true` listing replaced the previous list.
pub(crate) fn apply_skill_listing(
    value: &Value,
    order: &mut Vec<String>,
    descriptions: &mut BTreeMap<String, String>,
) -> bool {
    if value.get("type").and_then(Value::as_str) != Some("attachment") {
        return false;
    }
    let Some(attachment) = value.get("attachment").and_then(Value::as_object) else {
        return false;
    };
    if attachment.get("type").and_then(Value::as_str) != Some("skill_listing") {
        return false;
    }

    let names: Vec<String> = attachment
        .get("names")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .filter_map(valid_skill_name)
                .collect()
        })
        .unwrap_or_default();

    let content = attachment
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or("");

    let parsed = parse_skill_content(content, &names);
    let mut next_entries: Vec<(String, String)> = Vec::new();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();

    if !names.is_empty() {
        for name in names {
            let desc = parsed.get(&name).cloned().unwrap_or_default();
            if let Some(&idx) = seen.get(&name) {
                next_entries[idx].1 = desc;
            } else {
                seen.insert(name.clone(), next_entries.len());
                next_entries.push((name, desc));
            }
        }
        // Also keep any entry parsed from content if it wasn't listed in names (defensive).
        for (name, desc) in parsed {
            if !seen.contains_key(&name) {
                seen.insert(name.clone(), next_entries.len());
                next_entries.push((name, desc));
            }
        }
    } else {
        for (name, desc) in parsed {
            next_entries.push((name, desc));
        }
    }

    if next_entries.is_empty() {
        return false;
    }

    let is_initial = attachment.get("isInitial").and_then(Value::as_bool) == Some(true);
    if is_initial {
        order.clear();
        descriptions.clear();
    }
    for (name, desc) in next_entries {
        merge_skill_entry(order, descriptions, name, desc);
    }
    is_initial
}

fn merge_skill_entry(
    order: &mut Vec<String>,
    descriptions: &mut BTreeMap<String, String>,
    name: String,
    desc: String,
) {
    if !descriptions.contains_key(&name) {
        if order.len() >= MAX_SKILLS {
            return;
        }
        order.push(name.clone());
    }
    descriptions.insert(name, desc);
}

/// Validate and normalize a skill name: non-empty, no whitespace or control characters, bounded.
fn valid_skill_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_NAME_CHARS {
        return None;
    }
    if trimmed
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == '/')
    {
        return None;
    }
    Some(trimmed.to_string())
}

/// Parse `- name: description` entries from `attachment.content`.
///
/// When `known_names` is non-empty, matches `- <known_name>:` (longest name first so names sharing
/// a prefix like `a` and `a:b` never collide) so continuation lines starting with `- ` inside a
/// description are not mistaken for new skills. Falls back to `- <name>: <desc>` when
/// `known_names` is empty. Only the first non-empty line of each description is kept, truncated
/// to `MAX_DESC_CHARS`.
fn parse_skill_content(content: &str, known_names: &[String]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut sorted_names: Vec<&str> = known_names.iter().map(String::as_str).collect();
    sorted_names.sort_by_key(|name| std::cmp::Reverse(name.len()));

    let mut current_name: Option<String> = None;
    let mut current_desc: Vec<&str> = Vec::new();

    let flush =
        |name: Option<String>, lines: &mut Vec<&str>, out: &mut BTreeMap<String, String>| {
            if let Some(n) = name {
                let first = lines
                    .iter()
                    .map(|l| l.trim())
                    .find(|l| !l.is_empty())
                    .unwrap_or("");
                out.insert(n, truncate_chars(first, MAX_DESC_CHARS));
            }
            lines.clear();
        };

    for raw_line in content.lines() {
        let line = raw_line.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix("- ") {
            let matched = if !sorted_names.is_empty() {
                match_known_skill_header(rest, &sorted_names)
            } else {
                match_fallback_skill_header(rest)
            };
            if let Some((name, desc_start)) = matched {
                flush(current_name.take(), &mut current_desc, &mut out);
                current_name = Some(name);
                if !desc_start.is_empty() {
                    current_desc.push(desc_start);
                }
                continue;
            }
        }
        if current_name.is_some() {
            current_desc.push(line);
        }
    }
    flush(current_name.take(), &mut current_desc, &mut out);
    out
}

fn match_known_skill_header<'a>(rest: &'a str, sorted_names: &[&str]) -> Option<(String, &'a str)> {
    for &name in sorted_names {
        if let Some(after_name) = rest.strip_prefix(name) {
            if let Some(after_colon) = after_name.strip_prefix(':') {
                return Some((name.to_string(), after_colon.trim()));
            }
            if after_name.is_empty() {
                return Some((name.to_string(), ""));
            }
        }
    }
    None
}

fn match_fallback_skill_header(rest: &str) -> Option<(String, &str)> {
    let (candidate, after) = rest.split_once(':')?;
    let name = valid_skill_name(candidate)?;
    Some((name, after.trim()))
}

fn truncate_chars(s: &str, max: usize) -> String {
    let mut chars = s.chars();
    let collected: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        let mut out = String::with_capacity(collected.len() + 3);
        let head: String = collected.chars().take(max.saturating_sub(1)).collect();
        out.push_str(&head);
        out.push('…');
        out
    } else {
        collected
    }
}

#[cfg(test)]
mod tests;
