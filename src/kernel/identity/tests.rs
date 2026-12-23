use super::*;
use crate::infra::git::REPOSITORY_LOCATION_ENV;

#[test]
fn a_hub_key_is_read_back_from_its_slug_only_when_it_hashes_back() {
    let slug = slug_for("acme/widget", Some("WID-100"));
    // Lowercased, and still the same address.
    assert_eq!(
        hub_key_from_slug("acme/widget", &slug).as_deref(),
        Some("wid-100")
    );
    // `.` collapsed to `-`: the readable half names another hub, so nothing is claimed.
    let lossy = slug_for("acme/widget", Some("v1.2"));
    assert_eq!(hub_key_from_slug("acme/widget", &lossy), None);
    assert_eq!(
        hub_key_from_slug("acme/widget", &slug_for("acme/widget", None)),
        None
    );
    assert_eq!(
        hub_key_from_slug("acme/widget", &slug_for("acme/other", Some("x"))),
        None
    );
}

#[test]
fn parse_worktrees_reads_path_and_branch_of_each_entry() {
    let porcelain = b"worktree /repo/main\0HEAD 1111\0branch refs/heads/main\0\0\
        worktree /repo/wt/with space\0HEAD 2222\0branch refs/heads/feature/login-form\0\0\
        worktree /repo/wt/detached\0HEAD 3333\0detached\0\0\
        worktree /repo/wt/locked\0HEAD 4444\0branch refs/heads/locked-one\0locked in use\0\0\
        worktree /repo/wt/gone\0HEAD 5555\0detached\0prunable gitdir file points to non-existent location\0\0\
        worktree /repo/bare\0bare\0\0";
    let found: Vec<(String, Option<String>)> = parse_worktrees(porcelain)
        .unwrap()
        .into_iter()
        .map(|w| (w.path, w.branch))
        .collect();
    let want = |path: &str, branch: Option<&str>| (path.to_string(), branch.map(str::to_string));
    assert_eq!(
        found,
        [
            want("/repo/main", Some("main")),
            want("/repo/wt/with space", Some("feature/login-form")),
            want("/repo/wt/detached", None),
            want("/repo/wt/locked", Some("locked-one")),
            want("/repo/wt/gone", None),
            want("/repo/bare", None),
        ]
    );
    assert!(parse_worktrees(b"").unwrap().is_empty());
}

#[test]
fn parse_worktrees_keeps_newlines_in_paths_and_ignores_multiline_locked_reasons() {
    let porcelain = b"worktree /repo/main\0HEAD 1111\0branch refs/heads/main\0\0\
        worktree /repo/wt/team\nblue\0HEAD 2222\0branch refs/heads/blue\0\
        locked held by worker\nworktree /repo/wt/spurious\0\0";
    let found = parse_worktrees(porcelain).unwrap();
    assert_eq!(
        found,
        [
            Worktree {
                path: "/repo/main".to_string(),
                branch: Some("main".to_string()),
            },
            Worktree {
                path: "/repo/wt/team\nblue".to_string(),
                branch: Some("blue".to_string()),
            },
        ]
    );
}

#[test]
fn the_main_checkout_is_read_from_the_first_entry_s_path_alone() {
    // Neither a non-UTF-8 branch of the main checkout nor a non-UTF-8 linked path matters.
    let porcelain = b"worktree /repo/main\0HEAD 1111\0branch refs/heads/\xffodd\0\0\
        worktree /repo/wt/\xffbad\0HEAD 2222\0detached\0\0";
    assert!(parse_worktrees(porcelain).is_err());
    assert_eq!(
        first_worktree_path(porcelain).unwrap().as_deref(),
        Some("/repo/main")
    );
    assert_eq!(
        first_worktree_path(b"worktree /repo/team\nblue\0bare\0\0")
            .unwrap()
            .as_deref(),
        Some("/repo/team\nblue")
    );
    assert!(first_worktree_path(b"worktree /repo/\xffmain\0bare\0\0").is_err());
    assert_eq!(first_worktree_path(b"").unwrap(), None);
}

#[test]
fn parse_worktrees_rejects_non_utf8_paths_and_branches() {
    let bad_path = b"worktree /repo/wt/\xffbad\0HEAD 1111\0detached\0\0";
    let err = parse_worktrees(bad_path).unwrap_err();
    assert!(err.contains("UTF-8"), "{err}");

    let bad_branch = b"worktree /repo/main\0HEAD 1111\0branch refs/heads/\xffbad\0\0";
    let err = parse_worktrees(bad_branch).unwrap_err();
    assert!(err.contains("UTF-8"), "{err}");
}

#[test]
fn worktrees_keeps_a_linked_worktree_whose_path_holds_a_newline() {
    let _sandbox = crate::testing::Sandbox::empty();
    let root = tempfile::tempdir().unwrap();
    // git reports the resolved path, and macOS puts tempdirs behind /private.
    let root_dir = std::fs::canonicalize(root.path()).unwrap();
    let main_dir = root_dir.join("main");
    std::fs::create_dir(&main_dir).unwrap();
    crate::testing::init_repo(&main_dir, "main");

    let git_cmd = || {
        let mut cmd = std::process::Command::new("git");
        for name in REPOSITORY_LOCATION_ENV {
            cmd.env_remove(name);
        }
        cmd.current_dir(&main_dir);
        cmd
    };

    let commit = git_cmd()
        .args([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "--allow-empty",
            "--no-verify",
            "-m",
            "init",
        ])
        .output()
        .unwrap();
    assert!(
        commit.status.success(),
        "{}",
        String::from_utf8_lossy(&commit.stderr)
    );

    let worktree_dir = root_dir.join("team\nblue");
    let decoy_dir = root_dir.join("team");
    std::fs::create_dir(&decoy_dir).unwrap();

    let add = git_cmd()
        .args(["worktree", "add", "-q", "-b", "blue"])
        .arg(&worktree_dir)
        .output()
        .unwrap();
    assert!(
        add.status.success(),
        "{}",
        String::from_utf8_lossy(&add.stderr)
    );

    let main_str = main_dir.to_string_lossy().to_string();
    let worktree_str = worktree_dir.to_string_lossy().to_string();
    let decoy_str = decoy_dir.to_string_lossy().to_string();

    let listed = worktrees(&main_str).unwrap();
    let paths: Vec<&str> = listed.iter().map(|w| w.path.as_str()).collect();
    assert!(
        paths.contains(&worktree_str.as_str()),
        "expected {worktree_str:?} in {paths:?}"
    );
    assert!(
        !paths.contains(&decoy_str.as_str()),
        "unexpected {decoy_str:?} in {paths:?}"
    );
    assert_eq!(
        listed
            .iter()
            .find(|w| w.path == worktree_str)
            .and_then(|w| w.branch.as_deref()),
        Some("blue")
    );
    assert_eq!(main_worktree(Some(&worktree_dir)).unwrap(), main_str);
}

#[test]
fn git_s_repository_location_variables_do_not_move_the_current_worktree() {
    let sandbox = crate::testing::Sandbox::empty();
    let here = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    crate::testing::init_repo(here.path(), "main");
    crate::testing::init_repo(other.path(), "main");
    // git reports the resolved path, and macOS puts tempdirs behind /private.
    let here = std::fs::canonicalize(here.path()).unwrap();
    let other = std::fs::canonicalize(other.path()).unwrap();
    let other_git = other.join(".git");

    for name in REPOSITORY_LOCATION_ENV {
        let value = if name == "GIT_WORK_TREE" {
            &other
        } else {
            &other_git
        };
        let _var = crate::testing::EnvVar::set(&sandbox, name, value);
        assert_eq!(
            current_worktree(Some(&here)).as_deref(),
            Some(here.to_string_lossy().as_ref()),
            "{name}"
        );
    }
}

#[test]
fn a_worktree_list_git_cannot_give_is_an_error_not_an_empty_list() {
    // Empty would read as "no worker is running here", which is what lets a dispatch
    // past the limit.
    let dir = tempfile::tempdir().unwrap();
    assert!(linked_worktrees(&dir.path().to_string_lossy()).is_err());
}

#[test]
fn nwo_takes_the_last_two_segments_of_every_url_shape() {
    for url in [
        "git@github.com:acme/widget.git",
        "https://github.com/acme/widget",
        "https://github.com/acme/widget.git/",
        "ssh://git@github.com/acme/widget.git",
        "git://github.com/acme/widget",
    ] {
        assert_eq!(nwo_from_url(url).as_deref(), Some("acme/widget"), "{url}");
    }
}

#[test]
fn the_host_of_a_remote_is_read_out_of_any_of_its_shapes() {
    for (url, host) in [
        ("git@github.com:acme/widget.git", "github.com"),
        ("https://github.com/acme/widget", "github.com"),
        (
            "https://user@Git.Example.com:8443/acme/widget.git",
            "git.example.com",
        ),
        ("ssh://git@github.com:22/acme/widget.git", "github.com"),
        ("git://git.example.com/acme/widget", "git.example.com"),
    ] {
        assert_eq!(host_from_url(url).as_deref(), Some(host), "{url}");
    }
    assert_eq!(host_from_url(""), None);
    assert_eq!(host_from_url("widget"), None);
}

#[test]
fn nwo_is_none_when_there_is_no_remote() {
    assert_eq!(nwo_from_url(""), None);
    assert_eq!(nwo_from_url("widget"), None);
}

/// The repository's own hub, which is what every caller asking for no hub in
/// particular gets.
fn slugify(nwo: &str) -> String {
    slug_for(nwo, None)
}

#[test]
fn slug_collapses_separators_and_drops_the_rest() {
    assert!(slugify("acme/widget").starts_with("acme-widget-"));
    assert!(slugify("Acme/Widget.Team").starts_with("acme-widget-team-"));
    assert!(slugify("acme/my_widget").starts_with("acme-my-widget-"));
    assert!(slugify("acme/ウィジェット").starts_with("acme-"));

    // The readable half is not the address. These four collapse to the same characters
    // and used to be one slug, which meant one inbox: a report filed against any of
    // them arrived at whichever was asked about first.
    let together = [
        "acme/foo-bar",
        "acme/foo_bar",
        "acme/foo.bar",
        "acme-foo/bar",
    ];
    let slugs: std::collections::BTreeSet<String> = together.iter().map(|n| slugify(n)).collect();
    assert_eq!(slugs.len(), together.len(), "{slugs:?}");
    // Non-ASCII names collapsed to a bare prefix and shared it with each other.
    assert_ne!(slugify("acme/ウィジェット"), slugify("acme/ガジェット"));

    // Pinned to the value FNV-1a defines rather than to whatever this build computes:
    // the point of not using `DefaultHasher` is that an upgrade must not silently
    // re-address every inbox on the machine, and only a fixed expectation catches that.
    assert_eq!(fnv1a("acme/widget"), 0x8984_4950_9108_182c);
    assert_eq!(slugify("acme/widget"), "acme-widget-898449509108182c");
    // The config looks a repository up case-insensitively, so the address it derives
    // has to agree: one registered repository, one inbox.
    assert_eq!(slugify("Acme/Widget"), slugify("acme/widget"));
}

#[test]
fn two_owners_of_the_same_name_get_different_hubs() {
    assert_ne!(
        hub_name("orgA/app", None).unwrap(),
        hub_name("orgB/app", None).unwrap()
    );
    assert_eq!(
        hub_name("acme/widget", None).unwrap(),
        format!("{HUB_PREFIX}{}", slugify("acme/widget"))
    );
    assert!(
        hub_name("acme/widget", None)
            .unwrap()
            .starts_with("adjutant-acme-widget-")
    );
}

#[test]
fn a_name_with_no_ascii_left_is_an_error_rather_than_a_bare_prefix() {
    assert!(hub_name("ウィジェット", None).is_err());
}

/// The compatibility lock. There are hub records, inboxes and archives on disk under
/// the slug this used to produce, and a hub whose address moved on upgrade is a hub
/// nothing can reach and a pile of reports nobody reads. Pinned to the literal rather
/// than to `slugify` so that a change to *either* side fails here.
#[test]
fn asking_for_no_hub_in_particular_addresses_exactly_what_it_addressed_before() {
    assert_eq!(
        slug_for("acme/widget", None),
        "acme-widget-898449509108182c"
    );
    assert_eq!(slug_for("acme/widget", None), slugify("acme/widget"));
    assert_eq!(
        hub_name("acme/widget", None).unwrap(),
        "adjutant-acme-widget-898449509108182c"
    );
    // An identifier that is empty says nothing, so it addresses the same hub rather
    // than a nameless second one. Every gate in front of this drops blanks; this is
    // the one that has to hold when one of them is bypassed.
    assert_eq!(slug_for("acme/widget", Some("")), slugify("acme/widget"));
}

/// The point of the split: a second hub is a second address, not a second repository.
#[test]
fn a_hub_identifier_moves_the_address_and_nothing_else() {
    let plain = slug_for("acme/widget", None);
    let feature = slug_for("acme/widget", Some("wid-957"));
    assert_ne!(plain, feature);
    assert_ne!(feature, slug_for("acme/widget", Some("wid-958")));
    // Same repository, so the readable half still says which one — that is what a
    // person picks out of a state directory listing.
    assert!(feature.starts_with("acme-widget-wid-957-"), "{feature}");
    // Pinned like the plain slug beside it, and for the same reason: FNV-1a is written
    // out here precisely so that an address never moves under a running hub.
    assert_eq!(feature, "acme-widget-wid-957-5283c95d4f4cc314");
    // Case-folded like the repository half. `--hub WID-957` and `--hub wid-957` are
    // one hub, the way `Acme/Widget` and `acme/widget` are one repository.
    assert_eq!(slug_for("acme/widget", Some("WID-957")), feature);

    // The digest covers both halves. Identifiers that collapse to the same readable
    // characters would otherwise share an inbox — the same collapse the digest was
    // added to undo for repository names.
    let together = ["foo-bar", "foo_bar", "foo.bar"];
    let slugs: std::collections::BTreeSet<String> = together
        .iter()
        .map(|hub| slug_for("acme/widget", Some(hub)))
        .collect();
    assert_eq!(slugs.len(), together.len(), "{slugs:?}");
    // And it covers the repository half too, so one identifier does not merge two
    // repositories into one hub.
    assert_ne!(feature, slug_for("acme/gadget", Some("wid-957")));

    // An identifier with nothing readable in it still gets its own address, and still
    // reads as this repository rather than as a name ending in a stray separator.
    let opaque = slug_for("acme/widget", Some("ウィジェット"));
    assert_eq!(opaque, "acme-widget-75ea31bdae83ea93");
    assert_ne!(opaque, plain);
    assert_ne!(opaque, slug_for("acme/widget", Some("ガジェット")));

    assert_eq!(
        hub_name("acme/widget", Some("wid-957")).unwrap(),
        format!("{HUB_PREFIX}{feature}")
    );
}

#[test]
fn worktree_fallback_matches_the_convention_a_neighbour_tool_would_use() {
    // Under the main checkout rather than beside it: the procedure's "am I in a
    // worktree" check looks for this path, and a scattered sibling would not match it.
    assert_eq!(
        worktree_fallback(DEFAULT_WORKTREE_PATTERN, "/src/widget", "someone/WID-957").unwrap(),
        "/src/widget/.claude/worktrees/someone-WID-957"
    );
}

#[test]
fn the_branch_carries_the_owner_and_the_task_name() {
    assert_eq!(
        branch_fallback(DEFAULT_BRANCH_PATTERN, "someone", "app-1234"),
        "someone/app-1234"
    );
    // Two trackers, two keys, no collision — because the key is in the name.
    assert_ne!(
        branch_fallback(DEFAULT_BRANCH_PATTERN, "someone", "wid-233"),
        branch_fallback(DEFAULT_BRANCH_PATTERN, "someone", "xyz-233")
    );
}

#[test]
fn worktree_fallback_honours_a_nested_pattern() {
    assert_eq!(
        worktree_fallback(".worktrees/{name}", "/src/widget", "feat/x").unwrap(),
        "/src/widget/.worktrees/feat-x"
    );
}

#[test]
fn worktree_fallback_leaves_absolute_patterns_alone() {
    assert_eq!(
        worktree_fallback("/tmp/wt/{name}", "/src/widget", "feat/x").unwrap(),
        "/tmp/wt/feat-x"
    );
}

#[test]
fn a_branch_cannot_be_used_to_walk_out_of_the_checkout() {
    // `{name}` flattens slashes and so can only name one directory; `{branch}` keeps
    // them on purpose, which is also what let `..` through.
    for branch in ["../../../tmp/x", "feat/../../x", "..", "/etc/passwd", "  "] {
        assert!(
            worktree_fallback(DEFAULT_WORKTREE_PATTERN, "/src/widget", branch).is_err(),
            "{branch} was accepted"
        );
    }
    // A dot inside a component is a normal branch name and stays one.
    assert_eq!(
        worktree_fallback("{branch}", "/src/widget", "release/1.2.x").unwrap(),
        "/src/widget/release/1.2.x"
    );
}

#[test]
fn the_review_hub_resolves_outside_git_over_the_state_dir() {
    let sandbox = crate::testing::Sandbox::empty();
    let outside = tempfile::tempdir().unwrap();
    let info = resolve_in(Some(outside.path()), None, Some(" @review ")).unwrap();
    assert!(info.is_review());
    assert_eq!(info.slug, "review");
    assert_eq!(info.hub_name, "adjutant-review");
    assert_eq!(info.hub.as_deref(), Some("@review"));
    assert_eq!(info.nwo, "@review");
    assert_eq!(
        info.main,
        sandbox.state().join("review").to_string_lossy().to_string()
    );
    // The same answer by re-addressing another repository's info.
    let again = review_hub_at(&sandbox.state());
    assert_eq!(again, info);
    let repo = RepoInfo {
        main: "/repo".to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: slug_for("acme/widget", None),
        hub_name: hub_name("acme/widget", None).unwrap(),
        nwo_source: "argument",
    };
    assert_eq!(repo.addressed(Some("@review")).unwrap(), info);
}

#[test]
fn the_review_slug_has_no_digest_and_no_repository_or_task_hub_can_have_it() {
    assert_eq!(REVIEW_SLUG, "review");
    for slug in [
        slug_for("acme/widget", None),
        slug_for("acme/widget", Some("review")),
        slug_for("review", None),
        slug_for("@review", None),
        slug_for("acme/widget", Some("@review")),
    ] {
        assert_ne!(slug, REVIEW_SLUG);
        assert_eq!(slug.rsplit('-').next().map(str::len), Some(16), "{slug}");
    }
}

#[test]
fn the_review_hub_refuses_a_repository() {
    let _sandbox = crate::testing::Sandbox::empty();
    let err = resolve_in(None, Some("acme/widget"), Some("@review")).unwrap_err();
    assert!(err.contains("no repository"), "{err}");
}

#[test]
fn slug_matches_repo_accepts_default_and_parent_slugs_only() {
    assert!(slug_matches_repo("acme/app", &slug_for("acme/app", None)));
    assert!(slug_matches_repo(
        "acme/app",
        &slug_for("acme/app", Some("WID-12"))
    ));
    assert!(slug_matches_repo(
        "acme/app",
        &slug_for("acme/app", Some("v1.2"))
    ));
    assert!(!slug_matches_repo(
        "acme/app",
        &slug_for("acme/other", None)
    ));
    assert!(!slug_matches_repo(
        "acme/app",
        &slug_for("acme/other", Some("WID-12"))
    ));
    assert!(!slug_matches_repo("acme/app", "acme-app"));
    assert!(!slug_matches_repo("acme/app", "acme-app-0123456789abcde"));
    assert!(!slug_matches_repo("acme/app", "acme-app--0123456789abcdef"));
    assert!(!slug_matches_repo(
        "acme/app",
        "acme-app-FOO_BAR!-0123456789abcdef"
    ));
    assert!(!slug_matches_repo(
        "acme/app",
        "acme-app-0123456789abcdef".to_uppercase().as_str()
    ));
    assert!(!slug_matches_repo("", "acme-app-0123456789abcdef"));
}

fn one_worktree(path: &str) -> Vec<Worktree> {
    vec![Worktree {
        path: path.to_string(),
        branch: Some("main".to_string()),
    }]
}

#[test]
fn worktrees_shared_reuses_within_max_age_without_fetching_again() {
    let cache = WorktreesCache::new(None);
    let base = std::time::Instant::now();
    let mut fetches = 0;

    let first = worktrees_shared_from(
        &cache,
        "/repo/a",
        base,
        0,
        || None,
        || {
            fetches += 1;
            Ok(one_worktree("/repo/a"))
        },
    )
    .unwrap();
    let second = worktrees_shared_from(
        &cache,
        "/repo/a",
        base + std::time::Duration::from_millis(999),
        0,
        || None,
        || {
            fetches += 1;
            Ok(one_worktree("/repo/b"))
        },
    )
    .unwrap();

    assert_eq!(fetches, 1);
    assert_eq!(first, second);
}

#[test]
fn worktrees_shared_refetches_after_max_age() {
    let cache = WorktreesCache::new(None);
    let base = std::time::Instant::now();
    let mut fetches = 0;

    let first = worktrees_shared_from(
        &cache,
        "/repo/a",
        base,
        0,
        || None,
        || {
            fetches += 1;
            Ok(one_worktree("/repo/a"))
        },
    )
    .unwrap();
    let second = worktrees_shared_from(
        &cache,
        "/repo/a",
        base + SHARED_WORKTREES_MAX_AGE,
        0,
        || None,
        || {
            fetches += 1;
            Ok(one_worktree("/repo/b"))
        },
    )
    .unwrap();

    assert_eq!(fetches, 2);
    assert_eq!(first, one_worktree("/repo/a"));
    assert_eq!(second, one_worktree("/repo/b"));
}

#[test]
fn worktrees_shared_does_not_cache_errors() {
    let cache = WorktreesCache::new(None);
    let base = std::time::Instant::now();
    let mut fetches = 0;

    let first = worktrees_shared_from(
        &cache,
        "/repo/a",
        base,
        0,
        || None,
        || {
            fetches += 1;
            Err("git failed".to_string())
        },
    );
    assert!(first.is_err());
    assert_eq!(fetches, 1);

    let second = worktrees_shared_from(
        &cache,
        "/repo/a",
        base + std::time::Duration::from_millis(100),
        0,
        || None,
        || {
            fetches += 1;
            Ok(one_worktree("/repo/a"))
        },
    )
    .unwrap();
    assert_eq!(fetches, 2);
    assert_eq!(second, one_worktree("/repo/a"));

    let third = worktrees_shared_from(
        &cache,
        "/repo/a",
        base + SHARED_WORKTREES_MAX_AGE + std::time::Duration::from_millis(100),
        0,
        || None,
        || {
            fetches += 1;
            Err("git failed again".to_string())
        },
    );
    assert!(third.is_err());
    assert_eq!(fetches, 3);

    let fourth = worktrees_shared_from(
        &cache,
        "/repo/a",
        base + SHARED_WORKTREES_MAX_AGE + std::time::Duration::from_millis(200),
        0,
        || None,
        || {
            fetches += 1;
            Ok(one_worktree("/repo/b"))
        },
    )
    .unwrap();
    assert_eq!(fetches, 4);
    assert_eq!(fourth, one_worktree("/repo/b"));
}

#[test]
fn worktrees_shared_refetches_after_this_process_changed_the_worktrees() {
    let cache = WorktreesCache::new(None);
    let base = std::time::Instant::now();
    let mut fetches = 0;

    worktrees_shared_from(
        &cache,
        "/repo/a",
        base,
        0,
        || None,
        || {
            fetches += 1;
            Ok(one_worktree("/repo/a"))
        },
    )
    .unwrap();
    let after_change = worktrees_shared_from(
        &cache,
        "/repo/a",
        base + std::time::Duration::from_millis(10),
        1,
        || None,
        || {
            fetches += 1;
            Ok(one_worktree("/repo/b"))
        },
    )
    .unwrap();

    assert_eq!(fetches, 2);
    assert_eq!(after_change, one_worktree("/repo/b"));
}

/// Run an external `git` command directly (bypassing `infra::git::worktree_changes`) so tests
/// simulate changes made outside adjutant.
fn external_git(cwd: &Path, args: &[&str]) {
    let mut cmd = std::process::Command::new("git");
    for name in REPOSITORY_LOCATION_ENV {
        cmd.env_remove(name);
    }
    let out = cmd.current_dir(cwd).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn make_committed_repo(dir: &Path) {
    crate::testing::init_repo(dir, "main");
    external_git(
        dir,
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "--allow-empty",
            "--no-verify",
            "-m",
            "init",
        ],
    );
}

/// Capture a snapshot as if `RACY_MARGIN` has already elapsed since file creation, so tests can
/// exercise steady-state reuse and stamp invalidation without sleeping.
fn clean_snapshot(main: &Path) -> Option<WorktreesSnapshot> {
    let observed = std::time::SystemTime::now()
        + crate::infra::fs::RACY_MARGIN
        + std::time::Duration::from_secs(1);
    WorktreesSnapshot::capture(main, observed, crate::infra::fs::RACY_MARGIN)
}

#[test]
fn worktrees_shared_reuses_clean_snapshot_until_stat_max_age_and_ignores_commits() {
    let _sandbox = crate::testing::Sandbox::empty();
    let root = tempfile::tempdir().unwrap();
    let root_dir = std::fs::canonicalize(root.path()).unwrap();
    let main_dir = root_dir.join("main");
    let wt_dir = root_dir.join("wt-a");
    std::fs::create_dir(&main_dir).unwrap();
    make_committed_repo(&main_dir);
    external_git(
        &main_dir,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feat-a",
            wt_dir.to_str().unwrap(),
        ],
    );

    let main_str = main_dir.to_string_lossy().to_string();
    let cache = WorktreesCache::new(None);
    let base = std::time::Instant::now();
    let fetches = std::cell::Cell::new(0usize);

    let read = |at| {
        worktrees_shared_from(
            &cache,
            &main_str,
            at,
            0,
            || clean_snapshot(&main_dir),
            || {
                fetches.set(fetches.get() + 1);
                worktrees(&main_str)
            },
        )
        .unwrap()
    };

    let first = read(base);
    assert_eq!(fetches.get(), 1);
    assert_eq!(first.len(), 2);

    // Past the 1-second fallback TTL, the clean snapshot still serves the cached listing.
    let reused = read(base + std::time::Duration::from_secs(30));
    assert_eq!(fetches.get(), 1);
    assert_eq!(reused, first);

    // Commits on a branch in main or in a linked worktree do not invalidate the snapshot.
    for dir in [&main_dir, &wt_dir] {
        external_git(
            dir,
            &[
                "-c",
                "user.name=test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-q",
                "--allow-empty",
                "--no-verify",
                "-m",
                "next",
            ],
        );
    }
    assert_eq!(read(base + std::time::Duration::from_secs(40)), first);
    assert_eq!(fetches.get(), 1);

    // At the upper bound, git runs again even when nothing changed.
    assert_eq!(read(base + SHARED_WORKTREES_STAT_MAX_AGE), first);
    assert_eq!(fetches.get(), 2);
}

#[test]
fn worktrees_shared_detects_external_add_move_switch_detach_delete_and_remove() {
    let _sandbox = crate::testing::Sandbox::empty();
    let root = tempfile::tempdir().unwrap();
    let root_dir = std::fs::canonicalize(root.path()).unwrap();
    let main_dir = root_dir.join("main");
    let wt1 = root_dir.join("wt-1");
    let wt1_moved = root_dir.join("wt-1-moved");
    let wt2 = root_dir.join("wt-2");
    std::fs::create_dir(&main_dir).unwrap();
    make_committed_repo(&main_dir);

    let main_str = main_dir.to_string_lossy().to_string();
    let wt1_str = wt1.to_string_lossy().to_string();
    let wt1_moved_str = wt1_moved.to_string_lossy().to_string();
    let wt2_str = wt2.to_string_lossy().to_string();
    let cache = WorktreesCache::new(None);
    let mut now = std::time::Instant::now();
    let fetches = std::cell::Cell::new(0usize);

    let mut poll = || {
        now += std::time::Duration::from_secs(5);
        worktrees_shared_from(
            &cache,
            &main_str,
            now,
            0,
            || clean_snapshot(&main_dir),
            || {
                fetches.set(fetches.get() + 1);
                worktrees(&main_str)
            },
        )
        .unwrap()
    };

    // Start with only main (no .git/worktrees directory yet).
    let list = poll();
    assert_eq!(fetches.get(), 1);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].branch.as_deref(), Some("main"));

    // Unchanged poll hits the cache even without .git/worktrees.
    assert_eq!(poll(), list);
    assert_eq!(fetches.get(), 1);

    // 1. External add creates .git/worktrees.
    external_git(&main_dir, &["worktree", "add", "-q", "-b", "b1", &wt1_str]);
    let list = poll();
    assert_eq!(fetches.get(), 2);
    assert_eq!(
        list.iter()
            .find(|w| w.path == wt1_str)
            .and_then(|w| w.branch.as_deref()),
        Some("b1")
    );

    // 2. External add when .git/worktrees already exists.
    external_git(&main_dir, &["worktree", "add", "-q", "-b", "b2", &wt2_str]);
    let list = poll();
    assert_eq!(fetches.get(), 3);
    assert_eq!(list.len(), 3);

    // 3. External move rewrites the entry's gitdir file.
    external_git(&main_dir, &["worktree", "move", &wt1_str, &wt1_moved_str]);
    let list = poll();
    assert_eq!(fetches.get(), 4);
    assert!(list.iter().all(|w| w.path != wt1_str));
    assert!(list.iter().any(|w| w.path == wt1_moved_str));

    // 4. Branch switch in main checkout.
    external_git(&main_dir, &["switch", "-q", "-c", "main-alt"]);
    let list = poll();
    assert_eq!(fetches.get(), 5);
    assert_eq!(
        list.iter()
            .find(|w| w.path == main_str)
            .and_then(|w| w.branch.as_deref()),
        Some("main-alt")
    );

    // 5. Branch switch in linked worktree.
    external_git(&wt1_moved, &["switch", "-q", "-c", "b1-alt"]);
    let list = poll();
    assert_eq!(fetches.get(), 6);
    assert_eq!(
        list.iter()
            .find(|w| w.path == wt1_moved_str)
            .and_then(|w| w.branch.as_deref()),
        Some("b1-alt")
    );

    // 6. Detached HEAD in main checkout.
    external_git(&main_dir, &["checkout", "-q", "--detach", "HEAD"]);
    let list = poll();
    assert_eq!(fetches.get(), 7);
    assert_eq!(
        list.iter()
            .find(|w| w.path == main_str)
            .and_then(|w| w.branch.as_deref()),
        None
    );

    // 7. Detached HEAD in linked worktree.
    external_git(&wt1_moved, &["checkout", "-q", "--detach", "HEAD"]);
    let list = poll();
    assert_eq!(fetches.get(), 8);
    assert_eq!(
        list.iter()
            .find(|w| w.path == wt1_moved_str)
            .and_then(|w| w.branch.as_deref()),
        None
    );

    // 8. Deleting only the worktree directory keeps the same output as git worktree list.
    std::fs::remove_dir_all(&wt2).unwrap();
    let list = poll();
    assert_eq!(
        fetches.get(),
        8,
        "directory removal alone does not change git worktree list"
    );
    assert_eq!(list, worktrees(&main_str).unwrap());

    // 9. Pruning removes the deleted worktree on the next poll.
    external_git(&main_dir, &["worktree", "prune"]);
    let list = poll();
    assert_eq!(fetches.get(), 9);
    assert!(list.iter().all(|w| w.path != wt2_str));

    // 10. Removing the remaining linked worktree.
    external_git(&main_dir, &["worktree", "remove", &wt1_moved_str]);
    let list = poll();
    assert_eq!(fetches.get(), 10);
    assert_eq!(list.len(), 1);
}

#[test]
fn worktrees_shared_refetches_when_snapshot_is_racy() {
    let _sandbox = crate::testing::Sandbox::empty();
    let root = tempfile::tempdir().unwrap();
    let root_dir = std::fs::canonicalize(root.path()).unwrap();
    let main_dir = root_dir.join("main");
    std::fs::create_dir(&main_dir).unwrap();
    make_committed_repo(&main_dir);

    let main_str = main_dir.to_string_lossy().to_string();
    let cache = WorktreesCache::new(None);
    let base = std::time::Instant::now();
    let mut fetches = 0;

    // Newly written HEAD is within RACY_MARGIN, so the snapshot must not be trusted.
    let snap = WorktreesSnapshot::capture(
        &main_dir,
        std::time::SystemTime::now(),
        crate::infra::fs::RACY_MARGIN,
    )
    .unwrap();
    assert!(!snap.clean);

    worktrees_shared_from(
        &cache,
        &main_str,
        base,
        0,
        || {
            WorktreesSnapshot::capture(
                &main_dir,
                std::time::SystemTime::now(),
                crate::infra::fs::RACY_MARGIN,
            )
        },
        || {
            fetches += 1;
            worktrees(&main_str)
        },
    )
    .unwrap();
    worktrees_shared_from(
        &cache,
        &main_str,
        base + std::time::Duration::from_millis(50),
        0,
        || {
            WorktreesSnapshot::capture(
                &main_dir,
                std::time::SystemTime::now(),
                crate::infra::fs::RACY_MARGIN,
            )
        },
        || {
            fetches += 1;
            worktrees(&main_str)
        },
    )
    .unwrap();
    assert_eq!(fetches, 2);
}

#[test]
fn worktrees_shared_handles_separate_git_dir_and_relative_gitdir_file() {
    let _sandbox = crate::testing::Sandbox::empty();
    let root = tempfile::tempdir().unwrap();
    let root_dir = std::fs::canonicalize(root.path()).unwrap();

    // Case 1: --separate-git-dir
    let sep_work = root_dir.join("sep-work");
    let sep_git = root_dir.join("sep-git");
    let sep_wt = root_dir.join("sep-wt");
    std::fs::create_dir(&sep_work).unwrap();
    external_git(
        &sep_work,
        &[
            "init",
            "-q",
            "-b",
            "main",
            "--separate-git-dir",
            sep_git.to_str().unwrap(),
        ],
    );
    external_git(
        &sep_work,
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "--allow-empty",
            "--no-verify",
            "-m",
            "init",
        ],
    );
    assert!(sep_work.join(".git").is_file());

    let sep_str = sep_work.to_string_lossy().to_string();
    let cache = WorktreesCache::new(None);
    let mut now = std::time::Instant::now();
    let fetches = std::cell::Cell::new(0usize);
    let mut poll = || {
        now += std::time::Duration::from_secs(5);
        worktrees_shared_from(
            &cache,
            &sep_str,
            now,
            0,
            || clean_snapshot(&sep_work),
            || {
                fetches.set(fetches.get() + 1);
                worktrees(&sep_str)
            },
        )
        .unwrap()
    };

    assert_eq!(poll().len(), 1);
    assert_eq!(poll().len(), 1);
    assert_eq!(fetches.get(), 1);

    external_git(
        &sep_work,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "sep-b",
            sep_wt.to_str().unwrap(),
        ],
    );
    assert_eq!(poll().len(), 2);
    assert_eq!(fetches.get(), 2);

    // Case 2: submodule-style relative gitdir file.
    let sub_work = root_dir.join("sub-work");
    let modules_dir = root_dir.join("parent-git").join("modules").join("sub");
    std::fs::create_dir_all(&sub_work).unwrap();
    std::fs::create_dir_all(modules_dir.parent().unwrap()).unwrap();
    external_git(
        &sub_work,
        &[
            "init",
            "-q",
            "-b",
            "main",
            "--separate-git-dir",
            modules_dir.to_str().unwrap(),
        ],
    );
    external_git(
        &sub_work,
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "--allow-empty",
            "--no-verify",
            "-m",
            "init",
        ],
    );
    std::fs::write(sub_work.join(".git"), "gitdir: ../parent-git/modules/sub\n").unwrap();
    let sub_str = sub_work.to_string_lossy().to_string();
    let sub_snap = clean_snapshot(&sub_work).unwrap();
    assert!(sub_snap.dot_git_file.is_some());
    assert!(sub_snap.matches(&sub_work));
    assert_eq!(worktrees(&sub_str).unwrap().len(), 1);

    // Rewriting the .git pointer file invalidates the snapshot.
    std::fs::write(
        sub_work.join(".git"),
        "gitdir: ../parent-git/modules/./sub\n",
    )
    .unwrap();
    assert!(!sub_snap.matches(&sub_work));
}

#[test]
fn worktrees_shared_resolves_commondir_and_falls_back_on_unexpected_layout() {
    let _sandbox = crate::testing::Sandbox::empty();
    let root = tempfile::tempdir().unwrap();
    let root_dir = std::fs::canonicalize(root.path()).unwrap();
    let main_dir = root_dir.join("main");
    let wt_dir = root_dir.join("wt");
    std::fs::create_dir(&main_dir).unwrap();
    make_committed_repo(&main_dir);
    external_git(
        &main_dir,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "linked",
            wt_dir.to_str().unwrap(),
        ],
    );

    // A linked worktree has both a .git pointer file and a commondir file.
    let wt_snap = clean_snapshot(&wt_dir).unwrap();
    assert!(wt_snap.dot_git_file.is_some());
    assert!(wt_snap.commondir.is_some());
    assert_eq!(
        std::fs::canonicalize(&wt_snap.common_dir_path).unwrap(),
        main_dir.join(".git")
    );
    assert!(wt_snap.matches(&wt_dir));

    // An unexpected regular file inside .git/worktrees makes capture return None (1s fallback).
    let stray = main_dir.join(".git").join("worktrees").join("stray.lock");
    std::fs::write(&stray, "").unwrap();
    assert!(clean_snapshot(&main_dir).is_none());
    std::fs::remove_file(&stray).unwrap();
    assert!(clean_snapshot(&main_dir).is_some());

    // A broken .git pointer file falls back to None.
    let bad = root_dir.join("bad");
    std::fs::create_dir(&bad).unwrap();
    std::fs::write(bad.join(".git"), "not a gitdir pointer\n").unwrap();
    assert!(clean_snapshot(&bad).is_none());

    // A symlinked .git entry falls back to None.
    #[cfg(unix)]
    {
        let linked = root_dir.join("symlinked");
        std::fs::create_dir(&linked).unwrap();
        std::os::unix::fs::symlink(main_dir.join(".git"), linked.join(".git")).unwrap();
        assert!(clean_snapshot(&linked).is_none());
    }

    // A reftable-backed repository falls back to None because its HEAD files are static stubs.
    let reftable_dir = main_dir.join(".git").join("reftable");
    std::fs::create_dir(&reftable_dir).unwrap();
    assert!(clean_snapshot(&main_dir).is_none());
    std::fs::remove_dir(&reftable_dir).unwrap();
    assert!(clean_snapshot(&main_dir).is_some());
}

#[test]
fn worktrees_shared_refetches_next_call_when_change_happens_during_fetch() {
    let _sandbox = crate::testing::Sandbox::empty();
    let root = tempfile::tempdir().unwrap();
    let root_dir = std::fs::canonicalize(root.path()).unwrap();
    let main_dir = root_dir.join("main");
    std::fs::create_dir(&main_dir).unwrap();
    make_committed_repo(&main_dir);

    let main_str = main_dir.to_string_lossy().to_string();
    let cache = WorktreesCache::new(None);
    let base = std::time::Instant::now();
    let mut fetches = 0;

    // Simulate a branch switch happening after the snapshot is taken and before fetch returns.
    let first = worktrees_shared_from(
        &cache,
        &main_str,
        base,
        0,
        || clean_snapshot(&main_dir),
        || {
            fetches += 1;
            let stale = worktrees(&main_str)?;
            external_git(&main_dir, &["switch", "-q", "-c", "during-fetch"]);
            Ok(stale)
        },
    )
    .unwrap();
    assert_eq!(fetches, 1);
    assert_eq!(first[0].branch.as_deref(), Some("main"));

    // Because the snapshot was captured before fetch, the next call notices the changed HEAD.
    let second = worktrees_shared_from(
        &cache,
        &main_str,
        base + std::time::Duration::from_secs(5),
        0,
        || clean_snapshot(&main_dir),
        || {
            fetches += 1;
            worktrees(&main_str)
        },
    )
    .unwrap();
    assert_eq!(fetches, 2);
    assert_eq!(second[0].branch.as_deref(), Some("during-fetch"));
}
