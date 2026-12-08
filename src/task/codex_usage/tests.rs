use super::*;

use std::fs;

/// 2026-12-11, after every stamp used here but the ones that mean to be in the future.
const NOW: i64 = 1_797_000_000;
const WEEKLY_ONLY: &str = include_str!("../../fixtures/hooks/codex/rollout-weekly-only.jsonl");
const BOTH: &str = include_str!("../../fixtures/hooks/codex/rollout-five-hour-and-weekly.jsonl");

fn rollout(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, text).unwrap();
    path
}

fn window(used: f64, resets_at: i64) -> Option<RateWindow> {
    Some(RateWindow {
        used_percent: Some(used),
        resets_at: Some(resets_at),
        other: serde_json::Map::new(),
    })
}

/// A `token_count` line with `rate_limits` as given.
fn token_count(rate_limits: &str) -> String {
    format!(
        r#"{{"type":"event_msg","payload":{{"type":"token_count","info":null,"rate_limits":{rate_limits}}}}}"#
    )
}

#[test]
fn a_weekly_only_rollout_gives_the_seven_day_window_from_its_newest_event() {
    let dir = tempfile::tempdir().unwrap();
    let path = rollout(dir.path(), "r.jsonl", WEEKLY_ONLY);
    // The text of a tool output that holds `rate_limits` at 99%, the older event at 9% and the
    // `null` ones after the newest are all passed over.
    assert_eq!(
        codex_rollout_limits(&path),
        Some(CodexLimits {
            five_hour: None,
            seven_day: window(13.0, 1_796_954_279),
        })
    );
}

#[test]
fn a_rollout_with_both_windows_gives_both_from_its_newest_event() {
    let dir = tempfile::tempdir().unwrap();
    let path = rollout(dir.path(), "r.jsonl", BOTH);
    assert_eq!(
        codex_rollout_limits(&path),
        Some(CodexLimits {
            five_hour: window(62.5, 1_796_940_000),
            seven_day: window(44.0, 1_797_400_000),
        })
    );
}

#[test]
fn the_windows_are_told_apart_by_their_length_not_their_slot() {
    let dir = tempfile::tempdir().unwrap();
    let line = token_count(
        r#"{"limit_id":"codex","primary":{"used_percent":30.0,"window_minutes":10080,"resets_at":1797400000},"secondary":{"used_percent":7.0,"window_minutes":300,"resets_at":1796940000}}"#,
    );
    let path = rollout(dir.path(), "r.jsonl", &line);
    assert_eq!(
        codex_rollout_limits(&path),
        Some(CodexLimits {
            five_hour: window(7.0, 1_796_940_000),
            seven_day: window(30.0, 1_797_400_000),
        })
    );
}

#[test]
fn a_window_of_another_length_or_without_a_usable_figure_is_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let line = token_count(
        r#"{"primary":{"used_percent":-1.0,"window_minutes":300,"resets_at":1796940000},"secondary":{"used_percent":50.0,"window_minutes":60,"resets_at":1796940000}}"#,
    );
    let path = rollout(dir.path(), "r.jsonl", &line);
    assert_eq!(codex_rollout_limits(&path), None);

    // A reset time that is not after the epoch is no reset time; the figure stays.
    let line = token_count(
        r#"{"primary":{"used_percent":12.0,"window_minutes":300,"resets_at":0},"secondary":null}"#,
    );
    let path = rollout(dir.path(), "r2.jsonl", &line);
    assert_eq!(
        codex_rollout_limits(&path),
        Some(CodexLimits {
            five_hour: Some(RateWindow {
                used_percent: Some(12.0),
                resets_at: None,
                other: serde_json::Map::new(),
            }),
            seven_day: None,
        })
    );
}

#[test]
fn an_event_without_a_usable_window_does_not_hide_an_older_one() {
    let dir = tempfile::tempdir().unwrap();
    let text = format!(
        "{}\n{}\n",
        token_count(
            r#"{"limit_id":"codex","primary":{"used_percent":21.0,"window_minutes":10080,"resets_at":1797400000}}"#
        ),
        token_count(r#"{"limit_id":"codex","primary":null,"secondary":null}"#),
    );
    let path = rollout(dir.path(), "r.jsonl", &text);
    assert_eq!(
        codex_rollout_limits(&path),
        Some(CodexLimits {
            five_hour: None,
            seven_day: window(21.0, 1_797_400_000),
        })
    );
}

#[test]
fn limits_of_another_meter_are_not_the_accounts() {
    let dir = tempfile::tempdir().unwrap();
    let other = token_count(
        r#"{"limit_id":"other-meter","primary":{"used_percent":80.0,"window_minutes":10080,"resets_at":1797400000}}"#,
    );
    let path = rollout(dir.path(), "r.jsonl", &other);
    assert_eq!(codex_rollout_limits(&path), None);

    // No `limit_id` at all is read as Codex's own.
    let unnamed = token_count(
        r#"{"primary":{"used_percent":80.0,"window_minutes":10080,"resets_at":1797400000}}"#,
    );
    let path = rollout(dir.path(), "r2.jsonl", &unnamed);
    assert!(codex_rollout_limits(&path).is_some());
}

#[test]
fn only_a_token_count_event_message_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let limits = r#"{"limit_id":"codex","primary":{"used_percent":80.0,"window_minutes":10080,"resets_at":1797400000}}"#;
    let wrong_kind = format!(
        r#"{{"type":"response_item","payload":{{"type":"token_count","rate_limits":{limits}}}}}"#
    );
    let wrong_payload = format!(
        r#"{{"type":"event_msg","payload":{{"type":"agent_message","rate_limits":{limits}}}}}"#
    );
    let text = format!("{wrong_kind}\n{wrong_payload}\n");
    let path = rollout(dir.path(), "r.jsonl", &text);
    assert_eq!(codex_rollout_limits(&path), None);
}

#[test]
fn a_missing_file_a_directory_and_an_empty_file_have_no_limits() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(codex_rollout_limits(&dir.path().join("none.jsonl")), None);
    assert_eq!(codex_rollout_limits(dir.path()), None);
    let path = rollout(dir.path(), "empty.jsonl", "");
    assert_eq!(codex_rollout_limits(&path), None);
}

#[test]
fn a_line_that_is_not_json_or_is_cut_short_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let good = token_count(
        r#"{"limit_id":"codex","primary":{"used_percent":8.0,"window_minutes":10080,"resets_at":1797400000}}"#,
    );
    let cut = &good[..good.len() - 10];
    let text = format!("{good}\nnot json at all\n{cut}");
    let path = rollout(dir.path(), "r.jsonl", &text);
    assert_eq!(
        codex_rollout_limits(&path),
        Some(CodexLimits {
            five_hour: None,
            seven_day: window(8.0, 1_797_400_000),
        })
    );
}

#[test]
fn the_last_line_is_found_in_a_file_larger_than_one_chunk() {
    let dir = tempfile::tempdir().unwrap();
    let filler = format!(
        r#"{{"type":"response_item","payload":{{"output":"{}"}}}}"#,
        "x".repeat(5_000)
    );
    let old = token_count(
        r#"{"limit_id":"codex","primary":{"used_percent":1.0,"window_minutes":10080,"resets_at":1797400000}}"#,
    );
    let new = token_count(
        r#"{"limit_id":"codex","primary":{"used_percent":2.0,"window_minutes":10080,"resets_at":1797400000}}"#,
    );
    // The newest event sits far from the start and its line straddles a chunk boundary
    // wherever the file's end falls; the older one is never reached.
    for padding in [0usize, 1, 17, 4_000, 63_000] {
        let mut text = format!("{old}\n");
        for _ in 0..30 {
            text.push_str(&filler);
            text.push('\n');
        }
        text.push_str(&" ".repeat(padding));
        text.push_str(&new);
        text.push('\n');
        assert!(text.len() as u64 > CHUNK_BYTES * 2);
        let path = rollout(dir.path(), "big.jsonl", &text);
        assert_eq!(
            codex_rollout_limits(&path).unwrap().seven_day,
            window(2.0, 1_797_400_000),
            "padding {padding}"
        );
    }
}

#[test]
fn a_first_line_beyond_the_chunks_is_still_read_when_it_is_the_only_one() {
    let dir = tempfile::tempdir().unwrap();
    let line = token_count(&format!(
        r#"{{"limit_id":"codex","note":"{}","primary":{{"used_percent":3.0,"window_minutes":10080,"resets_at":1797400000}}}}"#,
        "y".repeat(200_000)
    ));
    let path = rollout(dir.path(), "r.jsonl", &line);
    assert_eq!(
        codex_rollout_limits(&path).unwrap().seven_day,
        window(3.0, 1_797_400_000)
    );
}

#[test]
fn a_line_longer_than_the_cap_is_skipped_and_an_older_line_before_it_is_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let old = token_count(
        r#"{"limit_id":"codex","primary":{"used_percent":1.0,"window_minutes":10080,"resets_at":1797400000}}"#,
    );
    let huge = format!(
        r#"{{"type":"response_item","payload":{{"output":"{}"}}}}"#,
        "z".repeat(MAX_READ_BYTES as usize + 1_000)
    );
    let path = rollout(dir.path(), "r.jsonl", &format!("{old}\n{huge}\n"));
    assert_eq!(codex_rollout_limits(&path), None);
}

fn set_modified(path: &Path, secs: u64) {
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs))
        .unwrap();
}

#[test]
fn the_newest_rollouts_come_from_every_day_directory_newest_first() {
    let home = tempfile::tempdir().unwrap();
    let sessions = home.path().join("sessions");
    let day = |y: &str, m: &str, d: &str| {
        let dir = sessions.join(y).join(m).join(d);
        fs::create_dir_all(&dir).unwrap();
        dir
    };
    // A session resumed today still writes into the directory it began in, however many newer
    // ones there are, in another month or year.
    let old = rollout(&day("2025", "01", "05"), "rollout-old.jsonl", "");
    set_modified(&old, 900);
    // Not newer than the others by name, only by modification time.
    let resumed = rollout(&day("2026", "11", "24"), "rollout-resumed.jsonl", "");
    set_modified(&resumed, 500);
    let across_month = rollout(&day("2026", "11", "30"), "rollout-a.jsonl", "");
    set_modified(&across_month, 100);
    for d in ["02", "03", "04", "05", "06"] {
        day("2026", "12", d);
    }
    let first = rollout(&day("2026", "12", "01"), "rollout-c.jsonl", "");
    let _ = rollout(&day("2026", "12", "01"), "notes.txt", "");
    let _ = rollout(&day("2026", "12", "01"), "rollout-d.json", "");
    fs::create_dir_all(sessions.join("tmp").join("2027")).unwrap();
    let second = rollout(&day("2026", "12", "01"), "rollout-e.jsonl", "");
    set_modified(&first, 700);
    set_modified(&second, 600);
    assert_eq!(
        newest_codex_rollouts(home.path()),
        vec![
            old.clone(),
            first.clone(),
            second.clone(),
            resumed.clone(),
            across_month.clone()
        ]
    );

    // Only the top five by modification time are kept.
    let d7 = day("2026", "12", "06");
    let extra: Vec<PathBuf> = (0..4)
        .map(|n| {
            let path = rollout(&d7, &format!("rollout-x{n}.jsonl"), "");
            set_modified(&path, 1_000 + n);
            path
        })
        .collect();
    let kept = newest_codex_rollouts(home.path());
    assert_eq!(kept.len(), 5);
    assert_eq!(
        kept[..4],
        [
            extra[3].clone(),
            extra[2].clone(),
            extra[1].clone(),
            extra[0].clone()
        ]
    );
    assert_eq!(kept[4], old);
}

#[test]
fn no_sessions_directory_has_no_rollouts() {
    let home = tempfile::tempdir().unwrap();
    assert!(newest_codex_rollouts(home.path()).is_empty());
    assert_eq!(newest_codex_limits(home.path(), NOW), None);
}

/// A rollout with one `token_count` line stamped `timestamp` (none when `None`).
fn stamped(timestamp: Option<&str>, used: f64) -> String {
    let stamp = timestamp.map_or(String::new(), |t| format!(r#""timestamp":"{t}","#));
    format!(
        r#"{{{stamp}"type":"event_msg","payload":{{"type":"token_count","info":null,"rate_limits":{{"limit_id":"codex","primary":{{"used_percent":{used},"window_minutes":10080,"resets_at":1797400000}}}}}}}}"#
    )
}

#[test]
fn the_observation_is_stamped_with_its_own_timestamp_or_the_files_mtime() {
    let dir = tempfile::tempdir().unwrap();
    let with = rollout(
        dir.path(),
        "a.jsonl",
        &stamped(Some("2026-12-07T11:00:28.450Z"), 1.0),
    );
    assert_eq!(codex_rollout_observation(&with).unwrap().1, 1_796_641_228);
    let without = rollout(dir.path(), "b.jsonl", &stamped(None, 1.0));
    set_modified(&without, 4_242);
    assert_eq!(codex_rollout_observation(&without).unwrap().1, 4_242);
    let garbled = rollout(dir.path(), "c.jsonl", &stamped(Some("yesterday"), 1.0));
    set_modified(&garbled, 4_243);
    assert_eq!(codex_rollout_observation(&garbled).unwrap().1, 4_243);
}

#[test]
fn the_newest_observation_wins_over_the_newest_file() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("sessions/2026/12/01");
    fs::create_dir_all(&dir).unwrap();
    // A was touched later, but what it holds was written earlier.
    let a = rollout(
        &dir,
        "rollout-a.jsonl",
        &stamped(Some("2026-12-01T09:00:00.000Z"), 10.0),
    );
    let b = rollout(
        &dir,
        "rollout-b.jsonl",
        &stamped(Some("2026-12-01T10:00:00.000Z"), 20.0),
    );
    set_modified(&a, 200);
    set_modified(&b, 100);
    assert_eq!(
        newest_codex_limits(home.path(), NOW).unwrap().seven_day,
        window(20.0, 1_797_400_000)
    );
    // A file with no figure at all is passed over, whatever its mtime.
    let c = rollout(&dir, "rollout-c.jsonl", &token_count("null"));
    set_modified(&c, 300);
    assert_eq!(
        newest_codex_limits(home.path(), NOW).unwrap().seven_day,
        window(20.0, 1_797_400_000)
    );
}

#[test]
fn an_observation_dated_in_the_future_is_ignored() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("sessions/2026/12/01");
    fs::create_dir_all(&dir).unwrap();
    let valid = rollout(
        &dir,
        "rollout-a.jsonl",
        &stamped(Some("2026-11-30T00:00:00.000Z"), 20.0),
    );
    let skewed = rollout(
        &dir,
        "rollout-b.jsonl",
        &stamped(Some("2027-01-01T00:00:00.000Z"), 5.0),
    );
    set_modified(&valid, 100);
    set_modified(&skewed, 200);
    assert_eq!(
        newest_codex_limits(home.path(), NOW).unwrap().seven_day,
        window(20.0, 1_797_400_000)
    );
    // Every candidate in the future: nothing to go by.
    assert_eq!(newest_codex_limits(home.path(), 1_000), None);
}
