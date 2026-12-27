//! Adding a watch and which repositories may be watched.

use serde_json::{Value, json};

use super::fixtures::*;
use crate::watch::*;

// ── adding, editing, the query ───────────────────────────────────────────────

#[test]
fn add_keeps_the_repository_lowercased_and_is_neither_running_nor_queried() {
    let (_sandbox, ctx) = hub_plain();
    let watch = add(&ctx, " Acme/Widget ", "  crashes  ", false, false).unwrap();
    assert_eq!(watch.repo, REPO);
    assert_eq!(watch.condition, "crashes");
    assert!(watch.query.is_none() && !watch.running);
    assert_eq!(watch.generation, 1);
    assert_eq!(watch.nonce.len(), 24);
    assert_eq!(
        list(&ctx.state, &ctx.repo.slug).unwrap(),
        vec![watch.clone()]
    );
    assert!(
        ctx.state
            .join("watch/acme-widget/acme/widget/watch.json")
            .is_file(),
        "keyed by hub slug and the lowercased repository"
    );
    assert!(
        add(&ctx, REPO, "again", false, false)
            .unwrap_err()
            .contains("already watched")
    );
}

#[test]
fn add_refuses_a_repository_that_is_not_this_hubs_and_writes_nothing() {
    let (_sandbox, ctx) = hub_plain();
    for bad in [
        "other/repo",
        "acme",
        "acme/widget/x",
        "/widget",
        "acme/",
        "acme/..",
        "acme/.",
        "../widget",
        "acme/wid get",
        "-acme/widget",
        "acme/wid;get",
        "",
    ] {
        assert!(add(&ctx, bad, "crashes", false, false).is_err(), "{bad}");
    }
    assert!(
        add(&ctx, REPO, "   ", false, false)
            .unwrap_err()
            .contains("condition")
    );
    assert!(!ctx.state.join("watch").exists());
}

#[test]
fn a_github_task_sources_issue_repo_may_be_watched() {
    let (_sandbox, ctx) = hub(r#"{"repos": {"acme/widget": {"taskSources": [
            {"type": "github", "issueRepo": "Acme/Tracker"},
            {"type": "jira", "issueRepo": "acme/jira"}
        ]}}}"#);
    // The test hub's settings come from the resolved config; set them as the config would.
    let mut ctx = ctx;
    ctx.settings.task_sources = vec![
        json!({"type": "github", "issueRepo": "Acme/Tracker"}),
        json!({"type": "jira", "issueRepo": "acme/jira"}),
    ];
    assert_eq!(
        add(&ctx, "acme/tracker", "x", false, false).unwrap().repo,
        "acme/tracker"
    );
    assert!(add(&ctx, "acme/jira", "x", false, false).is_err());
}

#[test]
fn a_watch_is_refused_on_a_parent_task_hub() {
    let sandbox = crate::testing::Sandbox::new(r#"{"repos": {}}"#);
    let repo = crate::kernel::identity::RepoInfo {
        main: "/tmp/acme-widget".to_string(),
        nwo: "Acme/Widget".to_string(),
        repo: "Widget".to_string(),
        hub: Some("ALPHA-1".to_string()),
        slug: "acme-widget-proj-1".to_string(),
        hub_name: "adjutant-acme-widget-proj-1".to_string(),
        nwo_source: "dirname",
    };
    let ctx = crate::registry::context_at(repo, sandbox.state()).unwrap();
    let err = add(&ctx, REPO, "crashes", false, false).unwrap_err();
    assert!(err.contains("repository's own hub"), "{err}");
    assert!(list(&ctx.state, &ctx.repo.slug).unwrap().is_empty());
}

#[test]
fn the_watchable_repositories_are_the_hubs_own_and_its_issue_repos() {
    let (_sandbox, ctx) = hub(
        r#"{"repos": {"Acme/Widget": {"taskSources": [{"type": "github", "issueRepo": "Acme/Tracker"}, {"type": "github", "issueRepo": "bad repo"}, {"type": "other", "issueRepo": "acme/ignored"}]}}}"#,
    );
    assert_eq!(
        watchable_repos(&ctx),
        vec!["acme/widget".to_string(), "acme/tracker".to_string()]
    );
    assert!(add(&ctx, "acme/tracker", "x", false, false).is_ok());
    assert!(add(&ctx, "acme/ignored", "x", false, false).is_err());
}

fn board_with_fields(owner: &str, number: Value) -> Value {
    json!({"type": "github-project", "projectOwner": owner, "projectNumber": number,
           "projectFields": {"status": "Status"}})
}

#[test]
fn the_issue_keys_widen_the_watchable_repositories_only_with_a_board() {
    let keys = json!({"acme/widget": "WID", "Example/App": "WEB", "acme/empty": "", "acme/num": 3, "bad repo": "X", " acme/spaced": "ABC"});
    let (_s, ctx) = board_hub(json!([board("acme", json!(7))]), keys.clone());
    assert_eq!(
        watchable_repos(&ctx),
        vec!["acme/widget".to_string(), "example/app".to_string()]
    );
    assert!(add(&ctx, "example/app", "x", false, false).is_ok());
    assert!(add(&ctx, "acme/empty", "x", false, false).is_err());
    assert!(add(&ctx, "acme/num", "x", false, false).is_err());
    assert!(add(&ctx, "acme/spaced", "x", false, false).is_err());
    // Only github sources: the keys do not widen the list. (A sandbox holds a lock: one at a time.)
    drop(_s);
    let (_s, ctx) = board_hub(
        json!([{"type": "github", "issueRepo": "acme/tracker"}]),
        keys,
    );
    assert_eq!(
        watchable_repos(&ctx),
        vec!["acme/widget".to_string(), "acme/tracker".to_string()]
    );
    assert!(add(&ctx, "example/app", "x", false, false).is_err());
}

#[test]
fn a_board_that_cannot_be_told_offers_no_board_only_repository() {
    let keys = json!({"example/app": "WEB"});
    let own = vec!["acme/widget".to_string()];
    for sources in [
        json!([board("acme", json!(1)), board("acme", json!(2))]),
        json!([
            board_with_fields("acme", json!(1)),
            board_with_fields("acme", json!(2))
        ]),
        json!([board("acme", json!(0))]),
        json!([board("acme", json!("x1"))]),
        json!([board("bad/owner", json!(1))]),
        json!([{"type": "github-project", "projectOwner": "acme"}]),
    ] {
        let (_s, ctx) = board_hub(sources.clone(), keys.clone());
        assert_eq!(watchable_repos(&ctx), own, "{sources}");
        assert!(add(&ctx, "example/app", "x", false, false).is_err());
    }
}

#[test]
fn a_board_repository_is_pinned_to_the_board_and_a_direct_one_never() {
    let keys = json!({"acme/widget": "WID", "acme/tracker": "XYZ", "example/app": "WEB"});
    let (_s, ctx) = board_hub(
        json!([
            board("acme", json!(1)),
            board_with_fields("Acme", json!("7")),
            {"type": "github", "issueRepo": "acme/tracker"}
        ]),
        keys,
    );
    assert_eq!(board_pin(&ctx, "acme/widget"), Ok(None));
    assert_eq!(board_pin(&ctx, "acme/tracker"), Ok(None));
    assert_eq!(
        board_pin(&ctx, "Example/App"),
        Ok(Some("project:Acme/7".to_string()))
    );
    assert!(board_pin(&ctx, "example/other").is_err());
}
