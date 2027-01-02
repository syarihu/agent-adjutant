//! The watch routes.

use super::super::routes::Route;
use super::fixtures::*;

// ── the watches ──────────────────────────────────────────────────────────────

#[test]
fn the_watch_routes_name_one_repository_and_refuse_a_path_that_climbs() {
    assert_eq!(
        parsed("GET", "/api/watches/Acme/Widget"),
        Ok(Some(Route::Watch("acme/widget".into())))
    );
    assert_eq!(
        parsed("POST", "/api/watches/acme/widget"),
        Ok(Some(Route::ActOnWatch("acme/widget".into())))
    );
    assert_eq!(parsed("POST", "/api/watches"), Ok(Some(Route::AddWatch)));
    // Other shapes are other routes' or none: `repos` and the list are the resident's.
    assert_eq!(parsed("GET", "/api/watches"), Ok(None));
    assert_eq!(parsed("GET", "/api/watches/repos"), Ok(None));
    assert_eq!(parsed("GET", "/api/watches/a/b/c"), Ok(None));
    assert_eq!(parsed("PUT", "/api/watches/acme/widget"), Ok(None));
    assert_eq!(parsed("DELETE", "/api/watches/acme/widget"), Ok(None));
    // A segment is as `normalize_repo` takes it, and an encoding is never decoded into one.
    for bad in [
        "/api/watches/../widget",
        "/api/watches/acme/..",
        "/api/watches/acme/.",
        "/api/watches/-acme/widget",
        "/api/watches/ac%2Fme/widget",
        "/api/watches/acme/wid%20get",
        "/api/watches//widget",
        "/api/watches/acme/",
    ] {
        assert!(parsed("GET", bad).is_err(), "{bad}");
        assert!(parsed("POST", bad).is_err(), "{bad}");
    }
    // They are served by a board a hub serves too.
    assert!(!Route::<String>::Watch("a/b".into()).resident_only());
    assert!(!Route::<String>::AddWatch.resident_only());
    assert!(!Route::<String>::ActOnWatch("a/b".into()).resident_only());
}

#[test]
fn a_watch_is_changed_only_by_a_request_that_proves_the_page_sent_it() {
    for path in ["/api/watches", "/api/watches/acme/widget"] {
        let without_token = request("POST", path, &[("Origin", "http://127.0.0.1:4577")]);
        assert_eq!(
            super::super::auth::refuse("secret", 4577, &without_token).map(|r| r.0),
            Some(403)
        );
        let without_origin = request("POST", path, &TOKEN_HEADER);
        assert_eq!(
            super::super::auth::refuse("secret", 4577, &without_origin).map(|r| r.0),
            Some(403)
        );
        let elsewhere = request(
            "POST",
            path,
            &[
                ("X-Adjutant-Token", "secret"),
                ("Origin", "http://evil.example"),
            ],
        );
        assert_eq!(
            super::super::auth::refuse("secret", 4577, &elsewhere).map(|r| r.0),
            Some(403)
        );
        let page = request(
            "POST",
            path,
            &[
                ("X-Adjutant-Token", "secret"),
                ("Origin", "http://127.0.0.1:4577"),
            ],
        );
        assert_eq!(super::super::auth::refuse("secret", 4577, &page), None);
    }
}

fn watch_board(sandbox: &crate::testing::Sandbox) -> crate::board::Server {
    let repo = crate::kernel::identity::RepoInfo {
        main: "/tmp/acme-widget".to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    };
    crate::board::Server {
        ctx: crate::registry::context_at(repo, sandbox.state()).unwrap(),
        token: "secret".to_string(),
        port: 0,
        resident: false,
        jules: Default::default(),
        hub_titles: Default::default(),
        last_lines: Default::default(),
        prompts: Default::default(),
        diffs: Default::default(),
        record_cache: Default::default(),
        machine: Default::default(),
        terminals: Default::default(),
        pr_poll: None,
        waits: Default::default(),
    }
}

/// What `route` answers for a request with `body`: the status code and the JSON.
fn send_json(
    server: &crate::board::Server,
    method: &str,
    path: &str,
    body: serde_json::Value,
) -> (u16, serde_json::Value) {
    let mut req = request(method, path, &TOKEN_HEADER);
    req.body = body.to_string().into_bytes();
    let (status, _, text) = answered(server, &req);
    let code = status.split(' ').nth(1).unwrap().parse().unwrap();
    (
        code,
        serde_json::from_str(&text).unwrap_or(serde_json::Value::Null),
    )
}

fn the_inbox(server: &crate::board::Server) -> Vec<crate::mail::Entry> {
    crate::mail::pending(&server.ctx.state, &server.ctx.repo.slug).messages
}

#[test]
fn adding_a_watch_asks_the_hub_for_a_query_once_and_an_edit_of_the_condition_asks_again() {
    use serde_json::json;
    let sandbox = crate::testing::Sandbox::empty();
    let server = watch_board(&sandbox);

    let (code, added) = send_json(
        &server,
        "POST",
        "/api/watches",
        json!({"repo": "Acme/Widget", "condition": "crashes", "writeAccessCheck": true}),
    );
    assert_eq!(code, 200, "{added}");
    assert_eq!(added["watch"]["repo"], "acme/widget");
    assert_eq!(added["watch"]["writeAccessCheck"], true);
    assert_eq!(added["watch"]["cleanupAfterDraft"], false);
    let (code, opted_in) = send_json(
        &server,
        "POST",
        "/api/watches/acme/widget",
        json!({"action": "edit", "cleanupAfterDraft": true}),
    );
    assert_eq!(code, 200, "{opted_in}");
    assert_eq!(opted_in["watch"]["cleanupAfterDraft"], true);
    assert_eq!(
        opted_in["watch"]["generation"],
        added["watch"]["generation"]
    );
    assert!(opted_in["asked"].is_null());
    assert_eq!(added["watch"]["readyWhenDone"], false);
    let (code, ready) = send_json(
        &server,
        "POST",
        "/api/watches/acme/widget",
        json!({"action": "edit", "readyWhenDone": true}),
    );
    assert_eq!(code, 200, "{ready}");
    assert_eq!(ready["watch"]["readyWhenDone"], true);
    assert_eq!(ready["watch"]["cleanupAfterDraft"], true);
    assert!(ready["asked"].is_null());
    assert_eq!(added["asked"], "posted");
    assert_eq!(added["askError"], serde_json::Value::Null);
    let waiting = the_inbox(&server);
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].kind, "watch");
    assert!(
        waiting[0]
            .tags
            .contains(&("watch-ask".into(), "query".into()))
    );
    assert!(
        waiting[0]
            .tags
            .contains(&("watch-repo".into(), "acme/widget".into()))
    );

    // A second watch of the same repository is refused and says nothing to the hub.
    let (code, again) = send_json(
        &server,
        "POST",
        "/api/watches",
        json!({"repo": "acme/widget", "condition": "other"}),
    );
    assert_eq!(code, 400);
    assert!(again["error"].as_str().unwrap().contains("already watched"));
    assert_eq!(the_inbox(&server).len(), 1);

    // A write access change is not a reason to make a query again; a new condition is, and the unread
    // ask for the old one does not stand in for it.
    let (code, edited) = send_json(
        &server,
        "POST",
        "/api/watches/acme/widget",
        json!({"action": "edit", "writeAccessCheck": false}),
    );
    assert_eq!(code, 200, "{edited}");
    assert_eq!(edited["asked"], serde_json::Value::Null);
    let (_, edited) = send_json(
        &server,
        "POST",
        "/api/watches/acme/widget",
        json!({"action": "edit", "condition": "something else"}),
    );
    assert_eq!(edited["asked"], "posted");
    assert_eq!(edited["watch"]["condition"], "something else");
    assert_eq!(edited["watch"]["cleanupAfterDraft"], true);
    assert_eq!(the_inbox(&server).len(), 2);
}

#[test]
fn a_proposed_query_is_confirmed_as_it_was_proposed_and_start_and_stop_move_the_watch() {
    use serde_json::json;
    let sandbox = crate::testing::Sandbox::empty();
    let server = watch_board(&sandbox);
    send_json(
        &server,
        "POST",
        "/api/watches",
        json!({"repo": "acme/widget", "condition": "crashes"}),
    );
    let act =
        |body: serde_json::Value| send_json(&server, "POST", "/api/watches/acme/widget", body);

    // Nothing is proposed yet.
    let (code, refused) = act(json!({"action": "confirm", "query": "label:bug", "generation": 1}));
    assert_eq!(code, 400);
    assert!(refused["error"].as_str().unwrap().contains("proposed"));

    crate::watch::propose_query(&server.ctx, "acme/widget", "label:bug", 1).unwrap();
    let (_, shown) = send_json(&server, "GET", "/api/watches/acme/widget", json!(null));
    assert_eq!(shown["proposedQuery"], "label:bug");
    assert_eq!(shown["state"], "pending");
    assert_eq!(
        act(json!({"action": "confirm", "query": "label:p1", "generation": 1})).0,
        400
    );
    // The generation is part of what was shown: missing, or another, is refused and changes nothing.
    assert_eq!(
        act(json!({"action": "confirm", "query": "label:bug"})).0,
        400
    );
    assert_eq!(
        act(json!({"action": "confirm", "query": "label:bug", "generation": 2})).0,
        400
    );
    let (_, still) = send_json(&server, "GET", "/api/watches/acme/widget", json!(null));
    assert_eq!(still["proposedQuery"], "label:bug");

    let (code, confirmed) =
        act(json!({"action": "confirm", "query": "label:bug", "generation": 1, "start": true}));
    assert_eq!(code, 200, "{confirmed}");
    assert_eq!(confirmed["watch"]["running"], true);
    assert_eq!(confirmed["watch"]["query"], "label:bug");
    assert!(confirmed["watch"].get("proposedQuery").is_none());

    let (_, stopped) = act(json!({"action": "stop"}));
    assert_eq!(stopped["watch"]["running"], false);
    let (_, started) = act(json!({"action": "start"}));
    assert_eq!(started["watch"]["running"], true);
}

#[test]
fn a_watch_is_removed_by_a_request_and_can_be_added_again() {
    use serde_json::json;
    let sandbox = crate::testing::Sandbox::empty();
    let server = watch_board(&sandbox);
    send_json(
        &server,
        "POST",
        "/api/watches",
        json!({"repo": "acme/widget", "condition": "crashes"}),
    );
    crate::watch::propose_query(&server.ctx, "acme/widget", "label:bug", 1).unwrap();
    crate::watch::confirm(&server.ctx, "acme/widget", "label:bug", 1, true).unwrap();
    let act =
        |body: serde_json::Value| send_json(&server, "POST", "/api/watches/acme/widget", body);

    // The page names the watch it showed: another one (added again since) is not removed.
    let (_, shown) = send_json(&server, "GET", "/api/watches/acme/widget", json!(null));
    let nonce = shown["nonce"].as_str().unwrap().to_string();
    for body in [
        json!({"action": "remove"}),
        json!({"action": "remove", "nonce": null}),
        json!({"action": "remove", "nonce": "  "}),
    ] {
        let (code, missing) = act(body);
        assert_eq!(code, 400);
        assert!(
            missing["error"]
                .as_str()
                .unwrap()
                .contains("nonce is required")
        );
    }
    let (code, refused) = act(json!({"action": "remove", "nonce": "another"}));
    assert_eq!(code, 400);
    assert!(refused["error"].as_str().unwrap().contains("not the watch"));
    assert_eq!(
        send_json(&server, "GET", "/api/watches/acme/widget", json!(null)).0,
        200
    );
    let (code, removed) = act(json!({"action": "remove", "nonce": nonce}));
    assert_eq!(code, 200, "{removed}");
    assert_eq!(removed["removed"]["repo"], "acme/widget");
    assert_eq!(removed["removed"]["openTasks"], json!([]));
    assert_eq!(removed["removed"]["claimedNotStarted"], json!([]));
    assert_eq!(
        send_json(&server, "GET", "/api/watches/acme/widget", json!(null)).0,
        400
    );
    // Nothing is left to remove.
    let (code, again) = act(json!({"action": "remove", "nonce": nonce}));
    assert_eq!(code, 400);
    assert!(again["error"].as_str().unwrap().contains("not watched"));

    let (code, added) = send_json(
        &server,
        "POST",
        "/api/watches",
        json!({"repo": "acme/widget", "condition": "crashes"}),
    );
    assert_eq!(code, 200, "{added}");
    // The generation goes on from the removed watch's.
    assert!(added["watch"]["generation"].as_u64().unwrap() > 2);
}

#[test]
fn a_bad_watch_request_is_a_400_that_changes_nothing() {
    use serde_json::json;
    let sandbox = crate::testing::Sandbox::empty();
    let server = watch_board(&sandbox);
    let post = |path: &str, body: serde_json::Value| send_json(&server, "POST", path, body).0;
    // A repository this hub may not watch, and one that is not a name.
    assert_eq!(
        post(
            "/api/watches",
            json!({"repo": "other/repo", "condition": "x"})
        ),
        400
    );
    assert_eq!(
        post("/api/watches", json!({"repo": "../x", "condition": "x"})),
        400
    );
    // Missing and mistyped fields.
    assert_eq!(post("/api/watches", json!({"condition": "x"})), 400);
    assert_eq!(post("/api/watches", json!({"repo": "acme/widget"})), 400);
    // A blank string is absent, not a condition.
    assert_eq!(
        post(
            "/api/watches",
            json!({"repo": "acme/widget", "condition": "   "})
        ),
        400
    );
    assert_eq!(
        post("/api/watches", json!({"repo": "  ", "condition": "x"})),
        400
    );
    assert_eq!(
        post(
            "/api/watches",
            json!({"repo": "acme/widget", "condition": 1})
        ),
        400
    );
    assert_eq!(
        post(
            "/api/watches",
            json!({"repo": "acme/widget", "condition": "x", "writeAccessCheck": "yes"})
        ),
        400
    );
    assert_eq!(post("/api/watches", json!([1])), 400);
    assert!(
        crate::watch::list(&server.ctx.state, &server.ctx.repo.slug)
            .unwrap()
            .is_empty()
    );
    assert!(the_inbox(&server).is_empty());

    send_json(
        &server,
        "POST",
        "/api/watches",
        json!({"repo": "acme/widget", "condition": "x"}),
    );
    let act = |body: serde_json::Value| post("/api/watches/acme/widget", body);
    assert_eq!(act(json!({"action": "explode"})), 400);
    assert_eq!(act(json!({})), 400);
    assert_eq!(act(json!({"action": "edit"})), 400);
    assert_eq!(act(json!({"action": "confirm"})), 400);
    assert_eq!(act(json!({"action": "start"})), 400);
    // A watch that is not there.
    assert_eq!(
        post("/api/watches/acme/none", json!({"action": "stop"})),
        400
    );
    let (code, _) = send_json(&server, "GET", "/api/watches/acme/none", json!(null));
    assert_eq!(code, 400);
}

#[test]
fn a_watch_is_read_with_its_issues_and_a_parent_task_hub_cannot_add_one() {
    use serde_json::json;
    let sandbox = crate::testing::Sandbox::empty();
    let server = watch_board(&sandbox);
    crate::testing::seed_watch(&server.ctx.state, "acme-widget", "acme/widget", &[4]);
    let (code, doc) = send_json(&server, "GET", "/api/watches/acme/widget", json!(null));
    assert_eq!(code, 200);
    assert_eq!(doc["repo"], "acme/widget");
    assert_eq!(doc["poll"]["visibility"], "private");
    assert_eq!(doc["items"]["waiting"][0]["title"], "Issue 4");

    let mut parent = watch_board(&sandbox);
    parent.ctx.repo.hub = Some("ALPHA-1".to_string());
    let (code, refused) = send_json(
        &parent,
        "POST",
        "/api/watches",
        json!({"repo": "acme/other", "condition": "x"}),
    );
    assert_eq!(code, 400);
    assert!(refused["error"].as_str().unwrap().contains("own hub"));
    // A record left on a parent task's hub is neither shown nor started there: it would never be polled.
    crate::testing::seed_watch(
        &parent.ctx.state,
        &parent.ctx.repo.slug,
        "acme/widget",
        &[4],
    );
    for (method, path, body) in [
        ("GET", "/api/watches/acme/widget", json!(null)),
        (
            "POST",
            "/api/watches/acme/widget",
            json!({"action": "start"}),
        ),
        (
            "POST",
            "/api/watches/acme/widget",
            json!({"action": "stop"}),
        ),
        (
            "POST",
            "/api/watches/acme/widget",
            json!({"action": "edit", "condition": "x"}),
        ),
    ] {
        let (code, refused) = send_json(&parent, method, path, body);
        assert_eq!(code, 400, "{method} {path}");
        assert!(
            refused["error"].as_str().unwrap().contains("own hub"),
            "{refused}"
        );
    }
}

#[test]
fn a_request_names_the_watch_of_pull_requests_by_its_role_and_an_unknown_role_is_refused() {
    use serde_json::json;
    let sandbox = crate::testing::Sandbox::empty();
    let server = watch_board(&sandbox);
    let add = |role: serde_json::Value| {
        let body = json!({"repo": "acme/widget", "condition": "ready", "role": role});
        send_json(&server, "POST", "/api/watches", body)
    };
    let (code, refused) = add(json!("pulls"));
    assert_eq!(code, 400, "{refused}");
    assert!(the_inbox(&server).is_empty());
    let (code, added) = add(json!("prs"));
    assert_eq!((code, &added["watch"]["role"]), (200, &json!("prs")));
    // Absent, null and blank are the one for issues, which is not there yet.
    let act = |body| send_json(&server, "POST", "/api/watches/acme/widget", body).0;
    assert_eq!(act(json!({"action": "stop"})), 400);
    assert_eq!(act(json!({"action": "stop", "role": "prs"})), 200);
    assert_eq!(add(json!("")).0, 200);

    let read = |role: Option<&str>| {
        let mut req = request("GET", "/api/watches/acme/widget", &TOKEN_HEADER);
        req.query = role
            .map(|role| ("role".to_string(), role.to_string()))
            .into_iter()
            .collect();
        let (_, _, text) = answered(&server, &req);
        serde_json::from_str::<serde_json::Value>(&text).unwrap()
    };
    assert_eq!(read(None)["role"], "issues");
    let prs = read(Some("prs"));
    assert_eq!(prs["role"], "prs");
    assert_eq!(
        prs["items"],
        json!({"received": [], "waiting": [], "skipped": []})
    );
    assert!(read(Some("nope"))["error"].is_string());
}
