use super::*;

/// Only an executable file counts: a directory called `terminal-notifier`, or a file
/// nobody may run, would send `default_command` down a branch that cannot deliver.
#[test]
fn the_path_search_wants_something_it_can_actually_run() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let path = std::ffi::OsString::from(format!("/nonexistent:{}", bin.display()));

    assert!(!in_path(&path, "terminal-notifier"));

    let file = bin.join("terminal-notifier");
    std::fs::write(&file, "#!/bin/sh\n").unwrap();
    assert!(!in_path(&path, "terminal-notifier"), "not executable yet");

    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(in_path(&path, "terminal-notifier"));

    std::fs::create_dir(bin.join("notify-send")).unwrap();
    assert!(
        !in_path(&path, "notify-send"),
        "a directory is not a program"
    );
}

#[test]
fn run_shell_trims_output_while_run_shell_raw_preserves_it() {
    assert_eq!(run_shell("printf '\\n  hello\\n\\n'").unwrap(), "hello");
    assert_eq!(
        run_shell_raw("printf '\\n  hello\\n\\n'").unwrap(),
        "\n  hello\n\n"
    );
    assert_eq!(
        run_shell_raw("printf '  boom\\n' >&2; exit 7"),
        Err("boom".to_string())
    );
}

#[cfg(unix)]
#[test]
fn program_cache_tracks_path_changes_missing_entries_and_removed_files() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let bin_a = dir.path().join("a");
    let bin_b = dir.path().join("b");
    std::fs::create_dir_all(&bin_a).unwrap();
    std::fs::create_dir_all(&bin_b).unwrap();

    let make_exec = |d: &Path, name: &str| {
        let p = d.join(name);
        std::fs::write(&p, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    };

    let mut cache = HashMap::new();
    let path_ab = OsString::from(format!("{}:{}", bin_a.display(), bin_b.display()));

    // Missing program is returned bare and not remembered.
    assert_eq!(
        resolve_program_with(&mut cache, "tool", Some(&path_ab)),
        PathBuf::from("tool")
    );
    assert!(!cache.contains_key("tool"));

    // Once installed later, it is found and cached.
    let tool_b = make_exec(&bin_b, "tool");
    assert_eq!(
        resolve_program_with(&mut cache, "tool", Some(&path_ab)),
        tool_b
    );
    assert_eq!(cache["tool"].resolved, tool_b);

    // Changing PATH to put another directory first re-resolves immediately.
    let tool_a = make_exec(&bin_a, "tool");
    let path_a_only = OsString::from(bin_a.display().to_string());
    assert_eq!(
        resolve_program_with(&mut cache, "tool", Some(&path_a_only)),
        tool_a
    );
    assert_eq!(cache["tool"].resolved, tool_a);

    // Removing the remembered file re-resolves even when PATH is unchanged.
    std::fs::remove_file(&tool_a).unwrap();
    assert_eq!(
        resolve_program_with(&mut cache, "tool", Some(&path_a_only)),
        PathBuf::from("tool")
    );
    assert!(!cache.contains_key("tool"));

    // Falling back to the next entry on PATH works after the first entry disappears.
    let tool_a2 = make_exec(&bin_a, "tool");
    assert_eq!(
        resolve_program_with(&mut cache, "tool", Some(&path_ab)),
        tool_a2
    );
    std::fs::remove_file(&tool_a2).unwrap();
    assert_eq!(
        resolve_program_with(&mut cache, "tool", Some(&path_ab)),
        tool_b
    );

    // Explicit paths bypass lookup and cache.
    let explicit = "/custom/bin/tool";
    assert_eq!(
        resolve_program_with(&mut cache, explicit, Some(&path_ab)),
        PathBuf::from(explicit)
    );
    assert!(!cache.contains_key(explicit));

    // Unsetting PATH drops the cached entry and returns the bare name.
    assert_eq!(
        resolve_program_with(&mut cache, "tool", None),
        PathBuf::from("tool")
    );
    assert!(!cache.contains_key("tool"));

    // Removing executable bit invalidates the cached path.
    assert_eq!(
        resolve_program_with(&mut cache, "tool", Some(&path_ab)),
        tool_b
    );
    std::fs::set_permissions(&tool_b, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(
        resolve_program_with(&mut cache, "tool", Some(&path_ab)),
        PathBuf::from("tool")
    );
    assert!(!cache.contains_key("tool"));
}

#[cfg(unix)]
#[test]
fn lookup_in_path_does_not_skip_past_relative_entries() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let abs_bin = dir.path().join("abs");
    std::fs::create_dir_all(&abs_bin).unwrap();
    let tool = abs_bin.join("adj-rel-test-tool");
    std::fs::write(&tool, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();

    // A relative entry before an absolute one prevents caching because the child's cwd decides it.
    let path = OsString::from(format!("relative-dir:{}", abs_bin.display()));
    assert_eq!(lookup_in_path(&path, "adj-rel-test-tool"), None);

    // A relative entry after the match (such as a trailing ':') does not block caching.
    let path = OsString::from(format!("{}:", abs_bin.display()));
    assert_eq!(lookup_in_path(&path, "adj-rel-test-tool"), Some(tool));
}

#[test]
fn run_program_outcome_keeps_spawn_and_exit_errors_distinct() {
    let missing = run_program_outcome("adjutant-definitely-missing-binary-1173", &[]);
    assert!(
        matches!(missing, Err(ProgramError::Spawn(_))),
        "{missing:?}"
    );

    let failed = run_program_outcome("sh", &["-c", "exit 3"]);
    assert_eq!(
        failed,
        Err(ProgramError::Failed(
            "command failed: sh -c exit 3".to_string()
        ))
    );
}

#[test]
fn run_program_outcome_raw_preserves_whitespace_and_keeps_error_kinds_distinct() {
    assert_eq!(
        run_program_outcome("sh", &["-c", "printf '\\n  hello\\n\\n'"]).unwrap(),
        "hello"
    );
    assert_eq!(
        run_program_outcome_raw("sh", &["-c", "printf '\\n  hello\\n\\n'"]).unwrap(),
        "\n  hello\n\n"
    );
    assert_eq!(
        run_program_outcome_raw("sh", &["-c", "printf '  boom\\n' >&2; exit 7"]),
        Err(ProgramError::Failed("boom".to_string()))
    );
    let missing = run_program_outcome_raw("adjutant-definitely-missing-binary-1177", &[]);
    assert!(
        matches!(missing, Err(ProgramError::Spawn(_))),
        "{missing:?}"
    );
}
