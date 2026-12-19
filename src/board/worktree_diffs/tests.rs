use super::*;

fn counts(files: usize) -> Uncommitted {
    Uncommitted {
        files,
        ..Uncommitted::default()
    }
}

fn due_at(diffs: &WorktreeDiffs, now: Instant) -> Vec<String> {
    due(&diffs.lock().by_path, now)
}

#[test]
fn a_worktree_never_read_is_due_and_shows_no_counts() {
    let diffs = WorktreeDiffs::default();
    diffs.want("board-a", "/w/a", true);
    assert_eq!(due_at(&diffs, Instant::now()), ["/w/a"]);
    assert_eq!(diffs.look("/w/a"), (None, None, None));
    assert_eq!(diffs.look("/w/elsewhere"), (None, None, None));
}

#[test]
fn a_listed_worktree_is_due_after_ten_seconds_and_another_after_a_minute() {
    let diffs = WorktreeDiffs::default();
    let at = Instant::now();
    diffs.want("board-a", "/w/up", true);
    diffs.want("board-a", "/w/down", false);
    diffs.store("/w/up", at, Ok(Some(counts(1))), Ok(None));
    diffs.store("/w/down", at, Ok(Some(counts(2))), Ok(None));
    assert!(due_at(&diffs, at + Duration::from_secs(9)).is_empty());
    assert_eq!(due_at(&diffs, at + Duration::from_secs(10)), ["/w/up"]);
    assert_eq!(
        due_at(&diffs, at + Duration::from_secs(60)),
        ["/w/down", "/w/up"]
    );
}

#[test]
fn a_failed_read_keeps_the_last_counts_and_says_why_until_one_succeeds() {
    let diffs = WorktreeDiffs::default();
    let at = Instant::now();
    diffs.want("board-a", "/w/a", true);
    diffs.store("/w/a", at, Ok(Some(counts(3))), Ok(Some(1)));
    diffs.store(
        "/w/a",
        at,
        Err("git could not read HEAD".to_string()),
        Ok(Some(1)),
    );
    assert_eq!(
        diffs.look("/w/a"),
        (
            Some(counts(3)),
            Some(1),
            Some("git could not read HEAD".to_string())
        )
    );
    diffs.store("/w/a", at, Ok(Some(counts(4))), Ok(Some(2)));
    assert_eq!(diffs.look("/w/a"), (Some(counts(4)), Some(2), None));
}

#[test]
fn a_directory_that_is_gone_clears_the_counts() {
    let diffs = WorktreeDiffs::default();
    diffs.want("board-a", "/w/a", true);
    diffs.store("/w/a", Instant::now(), Ok(Some(counts(3))), Ok(Some(1)));
    diffs.store("/w/a", Instant::now(), Ok(None), Ok(None));
    assert_eq!(diffs.look("/w/a"), (None, None, None));
}

#[test]
fn only_the_worktrees_still_listed_are_kept_and_a_forgotten_one_is_not_brought_back() {
    let diffs = WorktreeDiffs::default();
    diffs.want("board-a", "/w/a", true);
    diffs.want("board-a", "/w/b", true);
    diffs.keep_only("board-a", &HashSet::from(["/w/a".to_string()]));
    diffs.store("/w/b", Instant::now(), Ok(Some(counts(1))), Ok(None));
    assert_eq!(diffs.look("/w/b"), (None, None, None));
    assert_eq!(due_at(&diffs, Instant::now()), ["/w/a"]);
}

#[test]
fn a_shared_path_is_dropped_only_when_every_owner_stops_listing_it() {
    let diffs = WorktreeDiffs::default();
    let at = Instant::now();
    diffs.want("board-a", "/w/shared", true);
    diffs.want("board-b", "/w/shared", true);
    diffs.store("/w/shared", at, Ok(Some(counts(2))), Ok(Some(1)));

    diffs.keep_only("board-a", &HashSet::new());
    assert_eq!(diffs.look("/w/shared"), (Some(counts(2)), Some(1), None));

    diffs.keep_only("board-b", &HashSet::new());
    assert_eq!(diffs.look("/w/shared"), (None, None, None));
    assert!(due_at(&diffs, at).is_empty());
}

#[test]
fn due_returns_a_path_once_whatever_the_number_of_owners() {
    let diffs = WorktreeDiffs::default();
    diffs.want("board-a", "/w/shared", true);
    diffs.want("board-b", "/w/shared", true);
    diffs.want("board-c", "/w/shared", false);
    assert_eq!(due_at(&diffs, Instant::now()), ["/w/shared"]);
}

#[test]
fn an_entry_not_wanted_past_forget_after_is_not_due_and_is_dropped_by_keep_only() {
    let diffs = WorktreeDiffs::default();
    let old = Instant::now();
    diffs.want("board-a", "/w/stale", true);
    diffs.want("board-b", "/w/stale", true);
    diffs.store("/w/stale", old, Ok(Some(counts(1))), Ok(None));
    diffs.lock().by_path.get_mut("/w/stale").unwrap().wanted_at = Some(old);

    let after = old + DIFF_FORGET_AFTER;
    assert!(due_at(&diffs, after).is_empty());

    // Even if another owner still lists it, a stale entry is dropped.
    diffs.keep_only_at("board-a", &HashSet::from(["/w/stale".to_string()]), after);
    assert_eq!(diffs.look("/w/stale"), (None, None, None));
}

#[test]
fn an_entry_wanted_recently_by_any_owner_stays_due_and_kept() {
    let diffs = WorktreeDiffs::default();
    let base = Instant::now();
    diffs.want("board-a", "/w/active", true);
    diffs.want("board-b", "/w/active", true);
    diffs.store("/w/active", base, Ok(Some(counts(2))), Ok(None));
    // Owner b refreshed `wanted_at` after owner a went quiet.
    diffs.lock().by_path.get_mut("/w/active").unwrap().wanted_at =
        Some(base + Duration::from_secs(120));

    let check = base + DIFF_FORGET_AFTER;
    assert_eq!(due_at(&diffs, check), ["/w/active"]);

    diffs.keep_only_at("board-a", &HashSet::new(), check);
    assert_eq!(diffs.look("/w/active"), (Some(counts(2)), None, None));
}

#[test]
fn a_refresh_reads_what_is_due_on_a_thread_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gone").display().to_string();
    let diffs = Arc::new(WorktreeDiffs::default());
    diffs.want("board-a", &path, true);
    diffs.refresh(Instant::now());
    // A directory that is not there is read as such, which is an answer and not a failure.
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && due_at(&diffs, Instant::now()).contains(&path) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!due_at(&diffs, Instant::now()).contains(&path));
    assert_eq!(diffs.look(&path), (None, None, None));
    while Instant::now() < deadline && diffs.lock().reading {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!diffs.lock().reading);
}

#[test]
fn a_failed_unpushed_read_keeps_the_last_count_and_says_why_until_one_succeeds() {
    let diffs = WorktreeDiffs::default();
    let at = Instant::now();
    diffs.want("board-a", "/w/a", true);
    diffs.store("/w/a", at, Ok(Some(counts(0))), Ok(Some(2)));
    diffs.store(
        "/w/a",
        at,
        Ok(Some(counts(0))),
        Err("git could not count the unpushed commits".to_string()),
    );
    assert_eq!(
        diffs.look("/w/a"),
        (
            Some(counts(0)),
            Some(2),
            Some("git could not count the unpushed commits".to_string())
        )
    );
    diffs.store("/w/a", at, Ok(Some(counts(0))), Ok(Some(0)));
    assert_eq!(diffs.look("/w/a"), (Some(counts(0)), Some(0), None));
}
