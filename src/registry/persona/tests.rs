use super::*;
use std::collections::HashSet;

fn owners(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

fn on(root: &Path) {
    set_personas_enabled(root, true).unwrap();
}

fn png() -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend_from_slice(&[0; 16]);
    bytes
}

#[test]
fn the_built_in_pool_has_fifty_distinct_names_and_icons_of_five_shapes_and_ten_colours() {
    let pool = persona_pool(None);
    assert_eq!(pool.items.len(), 50);
    assert_eq!(pool.error, None);
    let names: HashSet<&str> = pool.items.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names.len(), 50);
    let romaji: HashSet<&str> = pool.items.iter().map(|p| p.name_en.as_str()).collect();
    assert_eq!(romaji.len(), 50);
    assert!(pool.items.iter().all(|p| {
        p.name
            .chars()
            .all(|c| ('\u{3041}'..='\u{309f}').contains(&c))
            && p.name_en.chars().all(|c| c.is_ascii_lowercase())
    }));
    let icons: HashSet<(&str, &str)> = pool
        .items
        .iter()
        .map(|p| match &p.icon {
            Icon::Shape { shape, color } => (*shape, *color),
            Icon::File { .. } => panic!("a built-in icon is drawn, not a file"),
        })
        .collect();
    assert_eq!(icons.len(), 50);
    for name in [
        "こまち",
        "さくら",
        "ひかり",
        "のぞみ",
        "もも",
        "あおい",
        "そら",
        "はな",
    ] {
        assert!(!names.contains(name), "{name} is a given name or a train");
    }
}

#[test]
fn a_machine_with_no_record_has_the_mode_on_and_the_first_name_starts_the_record() {
    let root = tempfile::tempdir().unwrap();
    assert!(read_personas(root.path(), None).enabled);
    assert!(personas_enabled(root.path()).unwrap());
    assert!(!personas_idle(root.path()).unwrap());
    // Freeing and moving names write nothing where there are none.
    assert!(!release_persona(root.path(), "task:a/1").unwrap());
    assert!(!rekey_persona(root.path(), "worker:a", "task:a/1").unwrap());
    let freed = retain_personas(root.path(), 0, &HashSet::new()).unwrap();
    assert_eq!(freed, Some(0));
    assert!(!root.path().join("personas.json").exists());

    ensure_personas(root.path(), None, &owners(&["task:a/1"])).unwrap();
    let read = read_personas(root.path(), None);
    assert!(read.of("task:a/1").is_some());
    // Written out, since an older binary reads a record that does not say as off.
    let text = std::fs::read_to_string(root.path().join("personas.json")).unwrap();
    let written: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(written["enabled"], true);
}

#[test]
fn turning_the_mode_off_with_no_record_is_kept() {
    let root = tempfile::tempdir().unwrap();
    set_personas_enabled(root.path(), false).unwrap();
    assert!(!personas_enabled(root.path()).unwrap());
    assert!(personas_idle(root.path()).unwrap());
}

#[test]
fn a_record_that_does_not_say_is_read_as_no_choice() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("personas.json"), r#"{"assignments": {}}"#).unwrap();
    assert!(personas_enabled(root.path()).unwrap());
}

#[test]
fn a_folder_that_cannot_be_used_gives_out_no_built_in_names_by_default() {
    let root = tempfile::tempdir().unwrap();
    let gone = root.path().join("nowhere");
    let dir = gone.to_str();
    assert!(ensure_personas(root.path(), dir, &owners(&["task:a/1"])).is_err());
    let read = read_personas(root.path(), dir);
    assert!(read.error.is_some() && read.of("task:a/1").is_none());
    assert!(!root.path().join("personas.json").exists());
}

#[test]
fn nothing_is_assigned_while_the_mode_is_off() {
    let root = tempfile::tempdir().unwrap();
    set_personas_enabled(root.path(), false).unwrap();
    ensure_personas(root.path(), None, &owners(&["task:a/1"])).unwrap();
    let read = read_personas(root.path(), None);
    assert!(!read.enabled);
    assert!(read.of("task:a/1").is_none());
    assert_eq!(read.error, None);
}

#[test]
fn an_owner_keeps_its_item_and_two_owners_never_share_one() {
    let root = tempfile::tempdir().unwrap();
    on(root.path());
    let all: Vec<String> = (0..50).map(|n| format!("task:a/{n}")).collect();
    ensure_personas(root.path(), None, &all).unwrap();
    let first = read_personas(root.path(), None);
    let keys: HashSet<String> = all
        .iter()
        .map(|o| first.of(o).expect("one for each of fifty").key.clone())
        .collect();
    assert_eq!(keys.len(), 50);
    ensure_personas(root.path(), None, &all).unwrap();
    let again = read_personas(root.path(), None);
    for owner in &all {
        assert_eq!(first.of(owner), again.of(owner));
    }
}

#[test]
fn an_exhausted_pool_leaves_the_next_owner_without_a_persona_and_is_not_an_error() {
    let root = tempfile::tempdir().unwrap();
    on(root.path());
    let all: Vec<String> = (0..51).map(|n| format!("task:a/{n}")).collect();
    ensure_personas(root.path(), None, &all).unwrap();
    let read = read_personas(root.path(), None);
    assert_eq!(all.iter().filter(|o| read.of(o).is_some()).count(), 50);
    // Once an owner lets go, the one left over gets the item.
    release_persona(root.path(), &all[0]).unwrap();
    ensure_personas(root.path(), None, &all[50..]).unwrap();
    assert!(read_personas(root.path(), None).of(&all[50]).is_some());
}

#[test]
fn off_then_on_gives_back_the_same_names() {
    let root = tempfile::tempdir().unwrap();
    on(root.path());
    ensure_personas(root.path(), None, &owners(&["hub:x", "task:a/1"])).unwrap();
    let before = read_personas(root.path(), None);
    set_personas_enabled(root.path(), false).unwrap();
    assert!(read_personas(root.path(), None).of("hub:x").is_none());
    // A session that starts while the mode is off is not given one.
    ensure_personas(root.path(), None, &owners(&["task:a/2"])).unwrap();
    on(root.path());
    let after = read_personas(root.path(), None);
    assert_eq!(before.of("hub:x"), after.of("hub:x"));
    assert_eq!(before.of("task:a/1"), after.of("task:a/1"));
    assert!(after.of("task:a/2").is_none());
}

#[test]
fn release_frees_the_item_and_retain_frees_the_owners_that_are_not_live() {
    let root = tempfile::tempdir().unwrap();
    on(root.path());
    ensure_personas(root.path(), None, &owners(&["a", "b", "c"])).unwrap();
    assert!(release_persona(root.path(), "a").unwrap());
    assert!(!release_persona(root.path(), "a").unwrap());
    let live: HashSet<String> = ["b".to_string()].into();
    let generation = persona_generation(root.path()).unwrap();
    assert_eq!(
        retain_personas(root.path(), generation, &live).unwrap(),
        Some(1)
    );
    let read = read_personas(root.path(), None);
    assert!(read.of("a").is_none() && read.of("c").is_none() && read.of("b").is_some());
}

#[test]
fn rekey_carries_the_persona_over_and_the_seen_name_wins_over_a_held_target() {
    let root = tempfile::tempdir().unwrap();
    on(root.path());
    ensure_personas(
        root.path(),
        None,
        &owners(&["worker:1", "task:a/1", "task:a/2"]),
    )
    .unwrap();
    let before = read_personas(root.path(), None);
    assert!(rekey_persona(root.path(), "worker:1", "task:a/9").unwrap());
    let after = read_personas(root.path(), None);
    assert!(after.of("worker:1").is_none());
    assert_eq!(after.of("task:a/9"), before.of("worker:1"));
    // The target already has one: the source's, the one that has been seen, takes its place.
    assert!(rekey_persona(root.path(), "task:a/1", "task:a/2").unwrap());
    let last = read_personas(root.path(), None);
    assert_eq!(last.of("task:a/2"), before.of("task:a/1"));
    assert!(last.of("task:a/1").is_none());
}

#[test]
fn a_corrupt_record_is_an_error_and_is_never_rewritten() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("personas.json");
    std::fs::write(&path, "{not json").unwrap();
    assert!(read_personas(root.path(), None).error.is_some());
    assert!(set_personas_enabled(root.path(), true).is_err());
    assert!(ensure_personas(root.path(), None, &owners(&["a"])).is_err());
    assert!(release_persona(root.path(), "a").is_err());
    assert!(retain_personas(root.path(), 0, &HashSet::new()).is_err());
    assert!(persona_generation(root.path()).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{not json");
}

#[test]
fn keys_this_binary_does_not_know_survive_a_write() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("personas.json"),
        r#"{"enabled": true, "assignments": {}, "x-newer": {"a": 1}}"#,
    )
    .unwrap();
    ensure_personas(root.path(), None, &owners(&["a"])).unwrap();
    let text = std::fs::read_to_string(root.path().join("personas.json")).unwrap();
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["x-newer"], json!({"a": 1}));
    assert!(value["assignments"]["a"].is_string());
}

#[test]
fn an_item_the_pool_no_longer_has_is_ignored_at_read_and_replaced_by_the_next_ensure() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("personas.json"),
        r#"{"enabled": true, "assignments": {"a": "file:gone.png"}}"#,
    )
    .unwrap();
    assert!(read_personas(root.path(), None).of("a").is_none());
    ensure_personas(root.path(), None, &owners(&["a"])).unwrap();
    assert!(
        read_personas(root.path(), None)
            .of("a")
            .is_some_and(|p| p.key.starts_with("builtin:"))
    );
}

#[test]
fn a_folder_of_images_is_the_pool_with_names_from_personas_json() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("01.png"), png()).unwrap();
    std::fs::write(dir.path().join("02.png"), png()).unwrap();
    std::fs::write(dir.path().join("icon.svg"), "<svg/>").unwrap();
    std::fs::write(dir.path().join("fake.png"), "not a png").unwrap();
    std::fs::write(dir.path().join("notes.txt"), "x").unwrap();
    std::fs::write(
        dir.path().join("personas.json"),
        r#"[{"file": "01.png", "name": "くり", "nameEn": "Kuri"},
            {"file": "../x.png", "name": "ぬけ"},
            {"file": "sub/x.png", "name": "ぬけ"}]"#,
    )
    .unwrap();
    let pool = persona_pool(dir.path().to_str());
    assert_eq!(pool.error, None);
    let listed: Vec<(&str, &str, &str)> = pool
        .items
        .iter()
        .map(|p| (p.key.as_str(), p.name.as_str(), p.name_en.as_str()))
        .collect();
    assert_eq!(
        listed,
        vec![("file:01.png", "くり", "Kuri"), ("file:02.png", "02", "02")]
    );
    // SVG, a file that is not what its name says, and the two names that are paths are said.
    assert_eq!(pool.warnings.len(), 4, "{:?}", pool.warnings);
}

#[test]
fn a_character_is_kept_when_usable_and_dropped_with_a_warning_when_not() {
    let dir = tempfile::tempdir().unwrap();
    for file in [
        "01.png", "02.png", "03.png", "04.png", "05.png", "06.png", "07.png", "08.png", "09.png",
    ] {
        std::fs::write(dir.path().join(file), png()).unwrap();
    }
    let list = serde_json::json!([
        {"file": "01.png", "name": "くり", "character": "  I say \"I\".\n\tShort and calm.  "},
        {"file": "02.png", "name": "かや", "character": "a".repeat(401)},
        {"file": "03.png", "name": "みの", "character": "bell\u{7}"},
        {"file": "04.png", "name": "ほし", "character": 7},
        {"file": "05.png", "name": "うみ", "character": " \n "},
        {"file": "06.png", "name": "そら", "character": null},
        {"file": "07.png", "name": "かぜ", "character": "a".repeat(400)},
        {"file": "08.png", "name": "ゆき", "character": "One.\r\nTwo."},
        {"file": "09.png", "name": "あめ", "character": "Calm\rBrisk"},
    ]);
    std::fs::write(dir.path().join("personas.json"), list.to_string()).unwrap();
    let pool = persona_pool(dir.path().to_str());
    assert_eq!(pool.error, None);
    let listed: Vec<(&str, Option<&str>)> = pool
        .items
        .iter()
        .map(|p| (p.name.as_str(), p.character.as_deref()))
        .collect();
    let long = "a".repeat(400);
    assert_eq!(
        listed,
        vec![
            ("くり", Some("I say \"I\".\n\tShort and calm.")),
            ("かや", None),
            ("みの", None),
            ("ほし", None),
            ("うみ", None),
            ("そら", None),
            ("かぜ", Some(long.as_str())),
            ("ゆき", Some("One.\nTwo.")),
            ("あめ", None),
        ]
    );
    // One warning for each of the five unusable ones, and none for `null` or for 400 characters.
    assert_eq!(pool.warnings.len(), 5, "{:?}", pool.warnings);
    assert!(
        pool.warnings.iter().all(
            |w| w.starts_with("personas.json: 0") && w.ends_with("has an unusable `character`")
        ),
        "{:?}",
        pool.warnings
    );
}

#[test]
fn no_character_means_none_without_a_warning_and_the_built_in_set_has_none() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("01.png"), png()).unwrap();
    std::fs::write(dir.path().join("02.png"), png()).unwrap();
    std::fs::write(
        dir.path().join("personas.json"),
        r#"[{"file": "01.png", "name": "くり"}]"#,
    )
    .unwrap();
    let pool = persona_pool(dir.path().to_str());
    assert!(pool.items.iter().all(|p| p.character.is_none()));
    assert!(pool.warnings.is_empty(), "{:?}", pool.warnings);
    assert!(
        persona_pool(None)
            .items
            .iter()
            .all(|p| p.character.is_none())
    );
}

#[test]
fn an_image_over_a_mebibyte_is_left_out_and_so_is_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let mut big = png();
    big.resize(1024 * 1024 + 1, 0);
    std::fs::write(dir.path().join("big.png"), big).unwrap();
    std::fs::write(dir.path().join("ok.png"), png()).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.path().join("ok.png"), dir.path().join("link.png")).unwrap();
    let pool = persona_pool(dir.path().to_str());
    let keys: Vec<&str> = pool.items.iter().map(|p| p.key.as_str()).collect();
    assert_eq!(keys, vec!["file:ok.png"]);
}

#[test]
fn a_folder_or_list_that_cannot_be_read_gives_an_error_and_keeps_the_assignments() {
    let root = tempfile::tempdir().unwrap();
    on(root.path());
    ensure_personas(root.path(), None, &owners(&["a"])).unwrap();
    let held = std::fs::read_to_string(root.path().join("personas.json")).unwrap();

    let missing = root.path().join("no-such-folder");
    let missing = missing.to_str();
    assert!(persona_pool(missing).error.is_some());
    let read = read_personas(root.path(), missing);
    assert!(read.error.is_some() && read.of("a").is_none());
    assert!(ensure_personas(root.path(), missing, &owners(&["a", "b"])).is_err());
    assert_eq!(
        std::fs::read_to_string(root.path().join("personas.json")).unwrap(),
        held
    );

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.png"), png()).unwrap();
    std::fs::write(dir.path().join("personas.json"), "[{").unwrap();
    assert!(persona_pool(dir.path().to_str()).error.is_some());
}

#[test]
fn the_icon_is_served_only_for_an_item_of_the_pool() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("01.png"), png()).unwrap();
    std::fs::write(dir.path().join("secret.txt"), "x").unwrap();
    let path = dir.path().to_str();
    let (bytes, kind) = persona_icon(path, "file:01.png").unwrap().unwrap();
    assert_eq!((bytes, kind), (png(), "image/png"));
    for key in [
        "file:secret.txt",
        "file:../01.png",
        "file:",
        "builtin:3",
        "01.png",
        "/etc/passwd",
    ] {
        assert!(persona_icon(path, key).unwrap().is_none(), "{key}");
    }
    assert!(persona_icon(None, "file:01.png").unwrap().is_none());
}

#[test]
fn a_taskless_worker_gets_one_key_kept_in_its_saved_session_and_task_workers_are_keyed_by_task() {
    let dir = tempfile::tempdir().unwrap();
    let wt = dir.path();
    assert_eq!(ensure_worker_persona_key(wt).unwrap(), None);
    save_worker_session(wt, "t", None, None, "sid-1", None, None).unwrap();
    let key = ensure_worker_persona_key(wt).unwrap().unwrap();
    assert!(key.starts_with("worker:"));
    assert_eq!(ensure_worker_persona_key(wt).unwrap(), Some(key.clone()));
    assert_eq!(persona_owner_of_worker("acme/widget", wt), Some(key));
    // Linked to a task, the owner is the task's, however the directory is named.
    relink_worker_session_for_test(wt);
    let owner = persona_owner_of_worker("acme/widget", wt).unwrap();
    assert!(
        owner.starts_with("task:") && owner.ends_with("/task-7"),
        "{owner}"
    );
}

fn relink_worker_session_for_test(wt: &Path) {
    let saved = worker_session(wt).unwrap();
    rewrite_worker_session(wt, &saved, "t", None, Some("task-7"), None, None).unwrap();
}

/// A worker starts while the boards are being read: the sweep must not act on a look that is stale.
#[test]
fn a_retain_after_a_write_since_the_look_frees_nothing_and_says_to_look_again() {
    let root = tempfile::tempdir().unwrap();
    on(root.path());
    ensure_personas(root.path(), None, &owners(&["old"])).unwrap();
    let generation = persona_generation(root.path()).unwrap();
    ensure_personas(root.path(), None, &owners(&["new"])).unwrap();
    assert_eq!(
        retain_personas(root.path(), generation, &HashSet::new()).unwrap(),
        None
    );
    let read = read_personas(root.path(), None);
    assert!(read.of("old").is_some() && read.of("new").is_some());
    // From a fresh look it goes through.
    let generation = persona_generation(root.path()).unwrap();
    assert_eq!(
        retain_personas(root.path(), generation, &HashSet::new()).unwrap(),
        Some(2)
    );
}

/// The sweep saw `hub:H`; the hub closed and started again before the retain wrote.
#[test]
fn a_hub_closed_and_started_between_the_scan_and_the_retain_keeps_its_new_name() {
    let root = tempfile::tempdir().unwrap();
    on(root.path());
    ensure_personas(root.path(), None, &owners(&["hub:h"])).unwrap();
    let generation = persona_generation(root.path()).unwrap();
    // The scan found the hub live...
    let live: HashSet<String> = ["hub:h".to_string()].into();
    // ...then it was closed (released) and started again (given a name).
    release_persona(root.path(), "hub:h").unwrap();
    ensure_personas(root.path(), None, &owners(&["hub:h"])).unwrap();
    // The live set of the first look no longer says what is true: nothing is freed.
    assert_eq!(
        retain_personas(root.path(), generation, &HashSet::new()).unwrap(),
        None
    );
    let _ = live;
    assert!(read_personas(root.path(), None).of("hub:h").is_some());
}

/// The job collected `worker:w` as a target; a link moved its name to the task before the write.
#[test]
fn an_ensure_after_a_rekey_since_the_look_gives_the_moved_key_no_fresh_name() {
    let root = tempfile::tempdir().unwrap();
    on(root.path());
    ensure_personas(root.path(), None, &owners(&["worker:w"])).unwrap();
    let generation = persona_generation(root.path()).unwrap();
    assert!(rekey_persona(root.path(), "worker:w", "task:a/1").unwrap());
    let written =
        ensure_personas_at(root.path(), None, &owners(&["worker:w"]), generation).unwrap();
    assert_eq!(written, Written::Retry);
    let read = read_personas(root.path(), None);
    assert!(read.of("worker:w").is_none() && read.of("task:a/1").is_some());
    // From a fresh look it is done.
    let generation = persona_generation(root.path()).unwrap();
    assert_eq!(
        ensure_personas_at(root.path(), None, &owners(&["x"]), generation).unwrap(),
        Written::Done
    );
}

#[test]
fn a_book_without_a_generation_reads_as_zero_and_keeps_counting_from_there() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("personas.json"),
        r#"{"enabled": true, "assignments": {}}"#,
    )
    .unwrap();
    assert_eq!(persona_generation(root.path()).unwrap(), 0);
    ensure_personas(root.path(), None, &owners(&["a"])).unwrap();
    assert_eq!(persona_generation(root.path()).unwrap(), 1);
    std::fs::write(root.path().join("personas.json"), r#"{"generation": "x"}"#).unwrap();
    assert!(persona_generation(root.path()).is_err());
}

#[test]
fn a_damaged_saved_session_is_an_error_and_a_missing_one_is_none() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        worker_session_checked(dir.path())
            .unwrap()
            .map(|s| s.session_id),
        None
    );
    std::fs::create_dir_all(dir.path().join(".claude")).unwrap();
    let path = dir.path().join(".claude").join("adjutant-session.json");
    std::fs::write(&path, "{oops").unwrap();
    assert!(worker_session_checked(dir.path()).is_err());
    std::fs::write(&path, "{}").unwrap();
    assert!(worker_session_checked(dir.path()).is_err());
    std::fs::write(&path, r#"{"sessionId": "s"}"#).unwrap();
    assert!(worker_session_checked(dir.path()).unwrap().is_some());
}

/// A failure of the file system on an image says nothing about the image: it fails the pool, and the
/// assignments are not touched, where an image that is not a usable one is only left out.
#[cfg(unix)]
#[test]
fn an_image_the_file_system_will_not_give_fails_the_pool_and_costs_nobody_their_name() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("01.png"), png()).unwrap();
    std::fs::write(dir.path().join("02.png"), png()).unwrap();
    let root = tempfile::tempdir().unwrap();
    on(root.path());
    let path = dir.path().to_str();
    ensure_personas(root.path(), path, &owners(&["a"])).unwrap();
    let held = std::fs::read_to_string(root.path().join("personas.json")).unwrap();

    let locked = dir.path().join("02.png");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    let readable = std::fs::File::open(&locked).is_ok();
    let pool = persona_pool(path);
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).unwrap();
    if readable {
        return; // running as a user the mode does not bind: nothing to observe
    }
    assert!(pool.error.is_some() && pool.items.is_empty(), "{pool:?}");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    let ensured = ensure_personas(root.path(), path, &owners(&["a", "b"]));
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(ensured.is_err());
    assert_eq!(
        std::fs::read_to_string(root.path().join("personas.json")).unwrap(),
        held
    );
}

/// A config that is not an object is an error for the machine's folder, and a write that depends on
/// the folder then leaves every assignment as it is.
#[test]
fn a_config_that_is_not_an_object_stops_the_machine_writes_and_costs_nobody_their_name() {
    let sandbox = crate::testing::Sandbox::new("[]");
    let root = sandbox.state();
    on(&root);
    ensure_personas(&root, None, &owners(&["a"])).unwrap();
    let held = std::fs::read_to_string(root.join("personas.json")).unwrap();
    assert!(ensure_machine_personas(&root, &owners(&["a", "b"])).is_err());
    let generation = persona_generation(&root).unwrap();
    assert!(ensure_machine_personas_at(&root, &owners(&["b"]), generation).is_err());
    assert_eq!(
        std::fs::read_to_string(root.join("personas.json")).unwrap(),
        held
    );
    assert!(read_machine_personas(&root).error.is_some());
}

/// A list that is a link to nothing is a list that cannot be read, and not a folder with no list.
#[cfg(unix)]
#[test]
fn a_dangling_personas_json_is_a_pool_error_and_an_absent_one_means_file_stems() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("01.png"), png()).unwrap();
    let pool = persona_pool(dir.path().to_str());
    assert_eq!(pool.error, None);
    assert_eq!(pool.items[0].name, "01");
    std::os::unix::fs::symlink(
        dir.path().join("moved.json"),
        dir.path().join("personas.json"),
    )
    .unwrap();
    let pool = persona_pool(dir.path().to_str());
    assert!(
        pool.error
            .as_deref()
            .is_some_and(|e| e.contains("link to nothing")),
        "{pool:?}"
    );
    assert!(pool.items.is_empty());
}

/// A file repaired in place keeps its name and its place in the listing; its size shows it.
#[test]
fn an_image_repaired_in_place_is_served_and_not_taken_for_the_oversized_file_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let mut big = png();
    big.resize(1024 * 1024 + 1, 0);
    std::fs::write(dir.path().join("01.png"), big).unwrap();
    let path = dir.path().to_str();
    // Too big: not in the pool.
    assert!(persona_icon(path, "file:01.png").unwrap().is_none());
    std::fs::write(dir.path().join("01.png"), png()).unwrap();
    assert!(persona_icon(path, "file:01.png").unwrap().is_some());
}

/// Taking the session lock makes no directory: a checkout that has gone stays gone.
#[test]
fn the_session_lock_makes_no_directory_in_a_checkout_that_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let wt = dir.path().join("wt");
    std::fs::create_dir_all(wt.join(".claude")).unwrap();
    assert!(with_worker_session_lock(&wt, || 1).unwrap().is_some());
    std::fs::remove_dir_all(&wt).unwrap();
    assert!(with_worker_session_lock(&wt, || 1).unwrap().is_none());
    assert!(!wt.exists());
}

/// Every request reads the folder as it is: an unreadable list makes the route fail, and mending it
/// makes the route serve again.
#[test]
fn an_unreadable_names_list_makes_the_icon_fail_and_mending_it_serves_the_image_again() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("01.png"), png()).unwrap();
    let path = dir.path().to_str();
    assert!(persona_icon(path, "file:01.png").unwrap().is_some());
    std::fs::write(dir.path().join("personas.json"), "[{oops").unwrap();
    assert!(persona_icon(path, "file:01.png").is_err());
    std::fs::write(dir.path().join("personas.json"), "[]").unwrap();
    assert!(persona_icon(path, "file:01.png").unwrap().is_some());
}

/// A second clone of a repository has the same board and is never visited by the sweep: a worker
/// with no task standing in it is not eligible, where one in the registered checkout is.
#[test]
fn a_taskless_worker_in_a_clone_the_sweep_does_not_visit_is_not_eligible() {
    let init = |dir: &Path| {
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .current_dir(dir)
                .status()
                .unwrap()
                .success()
        );
    };
    let root = tempfile::tempdir().unwrap();
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    init(a.path());
    init(b.path());
    let slug = crate::kernel::identity::slug_for("acme/widget", None);
    std::fs::create_dir_all(root.path().join("boards")).unwrap();
    std::fs::write(
        root.path().join("boards").join(format!("{slug}.json")),
        json!({"main": a.path(), "nwo": "acme/widget", "hub": null}).to_string(),
    )
    .unwrap();
    assert!(persona_board_known(root.path(), &slug, a.path(), false).unwrap());
    assert!(!persona_board_known(root.path(), &slug, b.path(), false).unwrap());
    // A task's owner is seen through its board, wherever the worker stands.
    assert!(persona_board_known(root.path(), &slug, b.path(), true).unwrap());
}

#[test]
fn persona_ids_are_kept_when_valid_and_bad_or_duplicate_ones_warn_without_dropping_the_name() {
    let dir = tempfile::tempdir().unwrap();
    for file in [
        "01.png", "02.png", "03.png", "04.png", "05.png", "06.png", "07.png", "08.png", "09.png",
        "10.png",
    ] {
        std::fs::write(dir.path().join(file), png()).unwrap();
    }
    let list = serde_json::json!([
        {"file": "01.png", "id": "kuri.01_a-b", "name": "くり"},
        {"file": "02.png", "id": "kuri.01_a-b", "name": "かや"},
        {"file": "03.png", "id": " has-space", "name": "みの"},
        {"file": "04.png", "id": "bad:colon", "name": "ほし"},
        {"file": "05.png", "id": "", "name": "うみ"},
        {"file": "06.png", "id": "a".repeat(65), "name": "そら"},
        {"file": "07.png", "id": 123, "name": "かぜ"},
        {"file": "08.png", "id": null, "name": "ゆき"},
        {"file": "09.png", "id": "a".repeat(64), "name": "あめ"},
        {"file": "10.png", "name": "つゆ"},
    ]);
    std::fs::write(dir.path().join("personas.json"), list.to_string()).unwrap();

    let pool = persona_pool(dir.path().to_str());
    assert_eq!(pool.error, None);
    let max_id = "a".repeat(64);
    let listed: Vec<(&str, Option<&str>, Option<String>)> = pool
        .items
        .iter()
        .map(|p| (p.name.as_str(), p.id.as_deref(), p.record_key()))
        .collect();
    assert_eq!(
        listed,
        vec![
            ("くり", Some("kuri.01_a-b"), Some("kuri.01_a-b".to_string())),
            ("かや", None, Some("file:02.png".to_string())),
            ("みの", None, Some("file:03.png".to_string())),
            ("ほし", None, Some("file:04.png".to_string())),
            ("うみ", None, Some("file:05.png".to_string())),
            ("そら", None, Some("file:06.png".to_string())),
            ("かぜ", None, Some("file:07.png".to_string())),
            ("ゆき", None, Some("file:08.png".to_string())),
            ("あめ", Some(max_id.as_str()), Some(max_id.clone())),
            ("つゆ", None, Some("file:10.png".to_string())),
        ]
    );
    assert_eq!(
        pool.warnings,
        vec![
            "personas.json: the id kuri.01_a-b is used more than once",
            "personas.json: 03.png has an unusable `id`",
            "personas.json: 04.png has an unusable `id`",
            "personas.json: 05.png has an unusable `id`",
            "personas.json: 06.png has an unusable `id`",
            "personas.json: 07.png has an unusable `id`",
        ]
    );
    // Built-in items never have an id or a record key.
    assert!(
        persona_pool(None)
            .items
            .iter()
            .all(|p| p.id.is_none() && p.record_key().is_none())
    );
}

#[test]
fn task_persona_records_returns_custom_task_assignments_only_and_errors_on_unreadable_input() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("01.png"), png()).unwrap();
    std::fs::write(dir.path().join("02.png"), png()).unwrap();
    std::fs::write(
        dir.path().join("personas.json"),
        json!([
            {"file": "01.png", "id": "kuri", "name": "くり"},
            {"file": "02.png", "name": "かや"},
        ])
        .to_string(),
    )
    .unwrap();
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("personas.json"),
        json!({
            "enabled": true,
            "assignments": {
                "task:acme-widget/t1": "file:01.png",
                "task:acme-widget/t2": "file:02.png",
                "task:acme-widget/t3": "builtin:0",
                "hub:acme-widget": "file:01.png",
                "worker:deadbeef": "file:02.png",
                "task:acme-widget/": "file:01.png",
                "task:/t4": "file:01.png",
            }
        })
        .to_string(),
    )
    .unwrap();

    let records = task_persona_records(root.path(), dir.path().to_str()).unwrap();
    assert_eq!(
        records,
        vec![
            (
                "acme-widget".to_string(),
                "t1".to_string(),
                "kuri".to_string()
            ),
            (
                "acme-widget".to_string(),
                "t2".to_string(),
                "file:02.png".to_string()
            ),
        ]
    );
    assert_eq!(
        task_persona_record(root.path(), dir.path().to_str(), "task:acme-widget/t1").unwrap(),
        Some("kuri".to_string())
    );
    assert_eq!(
        task_persona_record(root.path(), dir.path().to_str(), "task:acme-widget/t2").unwrap(),
        Some("file:02.png".to_string())
    );
    assert_eq!(
        task_persona_record(root.path(), dir.path().to_str(), "task:acme-widget/t3").unwrap(),
        None
    );
    assert_eq!(
        task_persona_record(root.path(), dir.path().to_str(), "task:acme-widget/none").unwrap(),
        None
    );

    // An item the pool no longer has (here the folder is unset, so the pool is the built-in one) is
    // recorded under the `file:` key the assignment holds; a built-in item still is not.
    assert_eq!(
        task_persona_records(root.path(), None).unwrap(),
        vec![
            (
                "acme-widget".to_string(),
                "t1".to_string(),
                "file:01.png".to_string()
            ),
            (
                "acme-widget".to_string(),
                "t2".to_string(),
                "file:02.png".to_string()
            ),
        ]
    );

    // Mode off still returns the kept assignments so a task finishing while off is recorded.
    set_personas_enabled(root.path(), false).unwrap();
    assert_eq!(
        task_persona_records(root.path(), dir.path().to_str()).unwrap(),
        records
    );
    assert_eq!(
        task_persona_record(root.path(), dir.path().to_str(), "task:acme-widget/t1").unwrap(),
        Some("kuri".to_string())
    );

    // Resolving record keys reads the folder pool directly, without consulting the mode.
    assert_eq!(
        persona_record_keys(dir.path().to_str(), "file:01.png").unwrap(),
        vec!["file:01.png".to_string(), "kuri".to_string()]
    );
    assert_eq!(
        persona_record_keys(dir.path().to_str(), "kuri").unwrap(),
        vec!["file:01.png".to_string(), "kuri".to_string()]
    );
    assert_eq!(
        persona_record_keys(dir.path().to_str(), "file:02.png").unwrap(),
        vec!["file:02.png".to_string()]
    );
    assert_eq!(
        persona_record_keys(dir.path().to_str(), "unknown").unwrap(),
        vec!["unknown".to_string()]
    );
    assert_eq!(
        persona_record_keys(dir.path().to_str(), "builtin:0").unwrap(),
        vec!["builtin:0".to_string()]
    );

    // Unreadable pool or book is an error, not empty.
    set_personas_enabled(root.path(), true).unwrap();
    let missing_dir = root.path().join("no-such-dir");
    assert!(task_persona_records(root.path(), missing_dir.to_str()).is_err());
    assert!(task_persona_record(root.path(), missing_dir.to_str(), "task:acme-widget/t1").is_err());
    assert!(persona_record_keys(missing_dir.to_str(), "file:01.png").is_err());

    std::fs::write(root.path().join("personas.json"), "{oops").unwrap();
    assert!(task_persona_records(root.path(), dir.path().to_str()).is_err());
    assert!(task_persona_record(root.path(), dir.path().to_str(), "task:acme-widget/t1").is_err());
}
