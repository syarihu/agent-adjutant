use super::*;

#[test]
fn a_missing_home_still_gives_an_absolute_anchor() {
    // A relative anchor puts the state directory under whatever directory the process
    // started in, so a hub and a worker started from different places end up with
    // different inboxes and neither can see anything wrong.
    for absent in [None, Some(""), Some("relative/home")] {
        let home = home_from(absent);
        assert!(home.is_absolute(), "{absent:?} gave {}", home.display());
    }
    assert_eq!(home_from(Some("/home/x")), PathBuf::from("/home/x"));
}

#[test]
fn the_home_fallback_is_absolute_and_not_shared_with_anyone() {
    // One shared directory would put two people's configs and inboxes in one place.
    for absent in [None, Some(""), Some("relative/home")] {
        let home = home_from(absent);
        assert!(home.is_absolute(), "{absent:?} gave {}", home.display());
        assert!(
            home.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("adjutant-no-home-"),
            "{}",
            home.display()
        );
    }
}

#[test]
fn a_relative_path_is_taken_from_the_current_directory() {
    let cwd = std::env::current_dir().unwrap();
    assert_eq!(absolute("wt/one"), cwd.join("wt/one"));
}

#[test]
fn a_home_path_is_expanded_and_then_left_alone() {
    let home = home_dir();
    assert_eq!(absolute("~/wt"), home.join("wt"));
    assert_eq!(absolute("~"), home);
}

#[test]
fn an_absolute_path_is_unchanged() {
    assert_eq!(absolute("/tmp/wt"), PathBuf::from("/tmp/wt"));
}

#[test]
fn a_config_dir_variable_that_says_nothing_is_the_default_directory() {
    let home = Path::new("/home/a");
    for v in [None, Some(""), Some("  "), Some("\t\n")] {
        assert_eq!(
            claude_config_dir_from(v, home),
            PathBuf::from("/home/a/.claude")
        );
        assert_eq!(codex_home_from(v, home), PathBuf::from("/home/a/.codex"));
        assert_eq!(dir_said(v), None);
    }
}

#[test]
fn a_config_dir_variable_that_says_something_is_used_as_given() {
    let home = Path::new("/home/a");
    assert_eq!(
        claude_config_dir_from(Some("/cfg/a"), home),
        PathBuf::from("/cfg/a")
    );
    assert_eq!(codex_home_from(Some("/cx"), home), PathBuf::from("/cx"));
    assert_eq!(
        claude_config_dir_from(Some("rel/cfg"), home),
        PathBuf::from("rel/cfg")
    );
    assert_eq!(dir_said(Some(" /cfg ")), Some(PathBuf::from(" /cfg ")));
    assert_eq!(
        agy_config_dir_from(home),
        PathBuf::from("/home/a/.gemini/config")
    );
}

// ── resolve_inside ───────────────────────────────────────────────────

fn tree() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("wt");
    std::fs::create_dir_all(root.join("docs")).unwrap();
    std::fs::write(root.join("docs/a.md"), "a").unwrap();
    std::fs::write(dir.path().join("outside.md"), "o").unwrap();
    dir
}

#[test]
fn a_relative_and_an_absolute_path_inside_the_root_are_found() {
    let dir = tree();
    let root = dir.path().join("wt");
    let real = std::fs::canonicalize(root.join("docs/a.md")).unwrap();
    let got = resolve_inside(&root, "docs/a.md").unwrap();
    assert_eq!(got.file, real);
    assert_eq!(got.relative, PathBuf::from("docs/a.md"));
    let abs = resolve_inside(&root, real.to_str().unwrap()).unwrap();
    assert_eq!(abs, got);
    assert!(resolve_inside(&root, "./docs/../docs/a.md").is_ok());
}

#[test]
fn nothing_or_a_nul_is_refused_and_a_tilde_is_not_the_home_directory() {
    let dir = tree();
    let root = dir.path().join("wt");
    assert_eq!(resolve_inside(&root, ""), Err(InsideRefusal::Empty));
    assert_eq!(resolve_inside(&root, "a\0.md"), Err(InsideRefusal::Empty));
    // Read as a directory called `~` under the root, which is not there.
    assert_eq!(
        resolve_inside(&root, "~/a.md"),
        Err(InsideRefusal::NotFound)
    );
}

#[test]
fn a_missing_file_or_root_is_not_found() {
    let dir = tree();
    let root = dir.path().join("wt");
    assert_eq!(
        resolve_inside(&root, "docs/none.md"),
        Err(InsideRefusal::NotFound)
    );
    assert_eq!(
        resolve_inside(&dir.path().join("gone"), "a.md"),
        Err(InsideRefusal::NotFound)
    );
}

#[test]
fn a_path_that_climbs_or_points_out_of_the_root_is_outside() {
    let dir = tree();
    let root = dir.path().join("wt");
    assert_eq!(
        resolve_inside(&root, "../outside.md"),
        Err(InsideRefusal::Outside)
    );
    assert_eq!(
        resolve_inside(&root, "docs/../../outside.md"),
        Err(InsideRefusal::Outside)
    );
    let abs = dir.path().join("outside.md");
    assert_eq!(
        resolve_inside(&root, abs.to_str().unwrap()),
        Err(InsideRefusal::Outside)
    );
}

#[test]
fn a_sibling_that_shares_the_roots_name_is_not_inside_it() {
    let dir = tree();
    let root = dir.path().join("wt");
    let sibling = dir.path().join("wt-other");
    std::fs::create_dir_all(&sibling).unwrap();
    std::fs::write(sibling.join("b.md"), "b").unwrap();
    assert_eq!(
        resolve_inside(&root, sibling.join("b.md").to_str().unwrap()),
        Err(InsideRefusal::Outside)
    );
}

#[cfg(unix)]
#[test]
fn a_symlink_is_followed_to_where_it_leads() {
    let dir = tree();
    let root = dir.path().join("wt");
    std::os::unix::fs::symlink(root.join("docs/a.md"), root.join("inner.md")).unwrap();
    std::os::unix::fs::symlink(dir.path().join("outside.md"), root.join("out.md")).unwrap();
    let got = resolve_inside(&root, "inner.md").unwrap();
    assert_eq!(got.relative, PathBuf::from("docs/a.md"));
    assert_eq!(resolve_inside(&root, "out.md"), Err(InsideRefusal::Outside));
}

#[test]
fn a_git_directory_is_refused_in_any_case() {
    let dir = tree();
    let root = dir.path().join("wt");
    for name in [".git", ".GIT", ".Git"] {
        let sub = root.join(name);
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("note.md"), "x").unwrap();
        // A `.git` directory is also a nested checkout's marker, but the name is what is said.
        assert_eq!(
            resolve_inside(&root, &format!("{name}/note.md")),
            Err(InsideRefusal::Git),
            "{name}"
        );
        std::fs::remove_dir_all(&sub).unwrap();
    }
}

#[test]
fn a_nested_checkout_is_refused_whether_its_git_is_a_file_or_a_directory() {
    let dir = tree();
    let root = dir.path().join("wt");
    let worker = root.join(".claude/worktrees/w/docs");
    std::fs::create_dir_all(&worker).unwrap();
    std::fs::write(worker.join("n.md"), "n").unwrap();
    std::fs::write(root.join(".claude/worktrees/w/.git"), "gitdir: x").unwrap();
    assert_eq!(
        resolve_inside(&root, ".claude/worktrees/w/docs/n.md"),
        Err(InsideRefusal::Git)
    );
    // The root's own `.git` is not a reason: a worktree has one.
    std::fs::write(root.join(".git"), "gitdir: y").unwrap();
    assert!(resolve_inside(&root, "docs/a.md").is_ok());
    std::fs::remove_file(root.join(".claude/worktrees/w/.git")).unwrap();
    std::fs::create_dir_all(root.join(".claude/worktrees/w/.git")).unwrap();
    assert_eq!(
        resolve_inside(&root, ".claude/worktrees/w/docs/n.md"),
        Err(InsideRefusal::Git)
    );
}
