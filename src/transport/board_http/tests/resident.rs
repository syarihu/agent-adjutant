//! The resident server: board paths, and the drafts of a PR with its reader.

use super::super::resident::split_board_path;
use super::fixtures::*;

#[test]
fn a_board_path_names_one_slug() {
    assert_eq!(
        split_board_path("/b/acme-x-1/api/state"),
        Some(("acme-x-1", "/api/state"))
    );
    assert_eq!(split_board_path("/b/acme-x-1"), Some(("acme-x-1", "/")));
    assert_eq!(split_board_path("/b/acme-x-1/"), Some(("acme-x-1", "/")));
    for refused in [
        "/b//x",
        "/b/../x",
        "/b/ACME/",
        "/b/",
        "/api/state",
        "/board/x",
    ] {
        assert_eq!(split_board_path(refused), None, "{refused}");
    }
}

// ── the drafts of a PR, and the terminal of its reader ──────────────

mod others_drafts {
    use super::super::super::resident::{route_resident, upgrade_resident};
    use super::*;
    use crate::board::Resident;
    use serde_json::{Value, json};
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    fn resident(root: &std::path::Path) -> Resident {
        Resident {
            root: root.to_path_buf(),
            token: TOKEN.to_string(),
            port: PORT,
            boards: Default::default(),
            machine: Default::default(),
            terminals: Default::default(),
            pr_poll: Default::default(),
            waits: Default::default(),
            owner_icons: Default::default(),
            viewer_login: Default::default(),
            diffs: Default::default(),
            record_cache: Default::default(),
            work_cache: Default::default(),
            emulators_dir: None,
            phone: Default::default(),
        }
    }

    fn put_record(root: &std::path::Path) {
        let record = json!({
            "id": "acme/widget#7", "repo": "Acme/Widget", "number": 7,
            "url": "https://github.com/acme/widget/pull/7",
            "registered": true, "title": "t", "base": "main", "head": "f", "headSha": "h1",
            "prState": "open", "additions": 1, "deletions": 1, "changedFiles": 1,
            "requested": true, "requestedAt": "20261001T000000Z",
            "firstSeenAt": "20261001T000000Z", "readAt": "20261001T000000Z"
        });
        let dir = root.join("others");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("acme~widget~7.json"), record.to_string()).unwrap();
    }

    /// The status and JSON body of the answer to one request.
    /// A record of a PR a watch received, as it is on disk.
    fn received(root: &std::path::Path, number: u64) {
        let record = json!({
            "id": format!("acme/widget#{number}"), "repo": "acme/widget", "number": number,
            "url": format!("https://github.com/acme/widget/pull/{number}"), "registered": true,
            "title": "T", "base": "main", "head": "fix", "headSha": "h2", "prState": "open",
            "additions": 1, "deletions": 1, "changedFiles": 1,
            "received": {"board": "b", "at": "20261001T000000Z", "since": "20261001T000000Z", "lookedSha": "h1"},
            "firstSeenAt": "20261001T000000Z", "readAt": "20261001T000000Z",
        });
        std::fs::create_dir_all(root.join("others")).unwrap();
        let file = root.join(format!("others/acme~widget~{number}.json"));
        std::fs::write(file, record.to_string()).unwrap();
    }

    fn send(resident: &Resident, method: &str, path: &str, body: Value) -> (u16, Value) {
        let mut req = request(method, path, &[]);
        req.body = body.to_string().into_bytes();
        let mut out = Vec::new();
        route_resident(resident, &req, &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        let code = head.split(' ').nth(1).unwrap().parse().unwrap();
        (code, serde_json::from_str(body).unwrap_or(Value::Null))
    }

    #[test]
    fn opening_a_received_pr_marks_the_head_that_was_shown() {
        let sandbox = crate::testing::Sandbox::empty();
        let root = sandbox.state();
        let resident = resident(&root);
        received(&root, 7);
        let listed = send(&resident, "GET", "/api/others", Value::Null).1;
        assert_eq!(listed["records"][0]["received"]["waiting"], true);
        let look = |body| send(&resident, "POST", "/api/others/looked", body);
        for bad in [
            json!({}),
            json!({"id": "acme/widget#7"}),
            json!({"id": "nope", "sha": "h2"}),
            json!({"id": "acme/widget#7", "sha": " "}),
        ] {
            assert_eq!(look(bad).0, 400);
        }
        assert_eq!(look(json!({"id": "acme/widget#8", "sha": "h2"})).0, 404);
        // The page showed an older head than the record has by now: that one was not seen.
        let (code, old) = look(json!({"id": "acme/widget#7", "sha": "h1"}));
        assert_eq!(
            (code, &old["record"]["received"]["waiting"]),
            (200, &json!(true))
        );
        let (code, seen) = look(json!({"id": "acme/widget#7", "sha": "h2"}));
        assert_eq!(
            (code, &seen["record"]["received"]["waiting"]),
            (200, &json!(false))
        );
    }

    #[test]
    fn a_received_pr_that_a_task_of_this_machine_has_is_left_to_the_task() {
        let sandbox = crate::testing::Sandbox::empty();
        let root = sandbox.state();
        let resident = resident(&root);
        received(&root, 7);
        received(&root, 8);
        let checkout = tempfile::tempdir().unwrap();
        let slug = crate::kernel::identity::slug_for("acme/widget", None);
        let repo = crate::kernel::identity::RepoInfo {
            main: checkout.path().to_string_lossy().to_string(),
            nwo: "acme/widget".to_string(),
            repo: "widget".to_string(),
            hub: None,
            hub_name: format!("adjutant-{slug}"),
            slug,
            nwo_source: "dirname",
        };
        crate::registry::note_board(&root, &repo);
        let ctx = crate::registry::context_at(repo, root.clone()).unwrap();
        let new = crate::task::NewTask {
            title: Some("Taken over".to_string()),
            ..Default::default()
        };
        let task = crate::task::create(&ctx, new, false).unwrap().task;
        let patch = crate::task::TaskPatch {
            pr: Some(Some("https://github.com/Acme/Widget/pull/7".to_string())),
            ..Default::default()
        };
        crate::task::update(&ctx, &task.id, &patch, false).unwrap();
        let listed = send(&resident, "GET", "/api/others", Value::Null).1;
        let ids: Vec<&Value> = listed["records"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| &r["id"])
            .collect();
        assert_eq!(ids, ["acme/widget#8"]);
    }

    fn ask(
        resident: &Resident,
        method: &str,
        id: Option<&str>,
        body: Option<&Value>,
    ) -> (u16, Value) {
        let mut req = request(method, "/api/others/drafts", &[]);
        if let Some(id) = id {
            req.query = vec![("id".to_string(), id.to_string())];
        }
        if let Some(body) = body {
            req.body = body.to_string().into_bytes();
        }
        let mut out = Vec::new();
        route_resident(resident, &req, &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        let status = text.split(' ').nth(1).unwrap().parse().unwrap();
        let body = text.split_once("\r\n\r\n").unwrap().1;
        (status, serde_json::from_str(body).unwrap_or(Value::Null))
    }

    /// The status and JSON body of a request to `path`.
    fn call(resident: &Resident, method: &str, path: &str) -> (u16, Value) {
        let mut out = Vec::new();
        route_resident(resident, &request(method, path, &[]), &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        let status = text.split(' ').nth(1).unwrap().parse().unwrap();
        let body = text.split_once("\r\n\r\n").unwrap().1;
        (status, serde_json::from_str(body).unwrap_or(Value::Null))
    }

    #[test]
    fn the_aide_routes_are_gone() {
        let sandbox = crate::testing::Sandbox::new("{}");
        let r = resident(&sandbox.state());
        for (method, path) in [
            ("GET", "/api/aide"),
            ("GET", "/api/aide/display"),
            ("POST", "/api/aide/open"),
            ("POST", "/api/aide/reset"),
        ] {
            let (status, _) = call(&r, method, path);
            assert_eq!(status, 404, "{method} {path}");
        }
    }

    #[test]
    fn the_server_route_answers_an_empty_list_until_a_check_has_run() {
        let root = tempfile::tempdir().unwrap();
        let r = resident(root.path());
        let (status, body) = call(&r, "GET", "/api/server");
        assert_eq!(status, 200);
        assert_eq!(body, json!({ "checkedAt": null, "checks": [] }));
    }

    #[test]
    fn the_server_route_carries_the_latest_result_and_a_recent_one_is_not_rerun() {
        use crate::board::{Check, CheckId, MachineChecks};
        let root = tempfile::tempdir().unwrap();
        let r = resident(root.path());
        let now = crate::infra::clock::now_secs();
        r.machine.set(MachineChecks {
            checks: vec![Check {
                id: CheckId::Gh,
                ok: false,
                fatal: false,
                detail: None,
            }],
            tmux: None,
            config_path: String::new(),
            tmux_backend: false,
            checked_at: now,
        });
        let (status, body) = call(&r, "GET", "/api/server");
        assert_eq!(status, 200);
        assert_eq!(body["checkedAt"], now);
        assert_eq!(body["checks"][0]["id"], "gh");
        assert_eq!(body["checks"][0]["ok"], false);
        assert!(body["checks"][0]["fix"].is_string());
        // Asked again at once, the answer is the one that was kept: no program is run.
        let (status, again) = call(&r, "POST", "/api/server/check");
        assert_eq!(status, 200);
        assert_eq!(again, body);
    }

    #[test]
    fn the_resident_serves_xterm_at_its_root_for_the_terminal_of_a_reader() {
        let root = tempfile::tempdir().unwrap();
        let r = resident(root.path());
        for (path, kind) in [
            ("/vendor/xterm.js", "text/javascript"),
            ("/vendor/xterm.css", "text/css"),
        ] {
            let mut out = Vec::new();
            route_resident(&r, &request("GET", path, &[]), &mut out).unwrap();
            let text = String::from_utf8(out).unwrap();
            assert!(text.starts_with("HTTP/1.1 200"), "{path}: {text:.80}");
            assert!(text.contains(kind), "{path}");
            assert!(text.len() > 1000, "{path}");
        }
        let mut out = Vec::new();
        route_resident(&r, &request("GET", "/vendor/other.js", &[]), &mut out).unwrap();
        assert!(String::from_utf8(out).unwrap().starts_with("HTTP/1.1 404"));
    }

    fn drafts() -> Value {
        json!({
            "version": 1, "fromSha": null,
            "drafts": [{"key": "r1", "source": "reader", "path": "src/a.rs", "line": 4,
                        "side": "right", "body": "why not a match?"}],
            "overall": {"body": "looks fine"}
        })
    }

    #[test]
    fn drafts_are_read_back_as_saved_and_404_before_the_first_save() {
        let root = tempfile::tempdir().unwrap();
        put_record(root.path());
        let r = resident(root.path());
        let (status, body) = ask(&r, "GET", Some("acme/widget#7"), None);
        assert_eq!((status, body["error"].as_str()), (404, Some("no drafts")));

        let (status, saved) = ask(
            &r,
            "POST",
            None,
            Some(&json!({"id": "acme/widget#7", "drafts": drafts()})),
        );
        assert_eq!(status, 200, "{saved}");
        assert_eq!(saved["id"], "acme/widget#7");
        assert!(saved["savedAt"].is_string());
        assert_eq!(saved["drafts"][0]["body"], "why not a match?");

        let (status, read) = ask(&r, "GET", Some("acme/widget#7"), None);
        assert_eq!((status, &read), (200, &saved));
    }

    #[test]
    fn a_get_for_a_bad_id_is_400() {
        let root = tempfile::tempdir().unwrap();
        let r = resident(root.path());
        for id in [None, Some("widget#7"), Some("not a pr")] {
            assert_eq!(ask(&r, "GET", id, None).0, 400, "{id:?}");
        }
    }

    #[test]
    fn a_save_that_is_not_valid_is_400_with_every_problem() {
        let root = tempfile::tempdir().unwrap();
        put_record(root.path());
        let r = resident(root.path());
        let mut bad = drafts();
        bad["drafts"][0]["line"] = json!(0);
        bad["drafts"][0]["key"] = json!("a b");
        let (status, body) = ask(
            &r,
            "POST",
            None,
            Some(&json!({"id": "acme/widget#7", "drafts": bad})),
        );
        assert_eq!(status, 400);
        assert_eq!(body["error"], "the drafts are not valid");
        assert_eq!(body["problems"].as_array().unwrap().len(), 2, "{body}");
        // Nothing was written.
        assert_eq!(ask(&r, "GET", Some("acme/widget#7"), None).0, 404);
    }

    #[test]
    fn what_a_get_answered_is_not_accepted_back_as_the_drafts() {
        let root = tempfile::tempdir().unwrap();
        put_record(root.path());
        let r = resident(root.path());
        let post = |drafts: &Value| {
            ask(
                &r,
                "POST",
                None,
                Some(&json!({"id": "acme/widget#7", "drafts": drafts})),
            )
        };
        let (_, saved) = post(&drafts());
        // `id` and `savedAt` are the server's, so echoing them is an unknown key.
        let (status, body) = post(&saved);
        assert_eq!(status, 400);
        assert!(
            body["problems"][0]
                .as_str()
                .unwrap()
                .contains("unknown field")
        );
    }

    #[test]
    fn a_save_needs_an_id_an_object_and_a_record() {
        let root = tempfile::tempdir().unwrap();
        let r = resident(root.path());
        let cases = [
            (json!({"drafts": drafts()}), 400),
            (json!({"id": "nope", "drafts": drafts()}), 400),
            (json!({"id": "acme/widget#7"}), 400),
            (json!({"id": "acme/widget#7", "drafts": []}), 400),
            // A PR adj has no record of.
            (json!({"id": "acme/widget#7", "drafts": drafts()}), 404),
        ];
        for (body, want) in cases {
            assert_eq!(ask(&r, "POST", None, Some(&body)).0, want, "{body}");
        }
        let mut req = request("POST", "/api/others/drafts", &[]);
        req.body = b"not json".to_vec();
        let mut out = Vec::new();
        route_resident(&r, &req, &mut out).unwrap();
        assert!(String::from_utf8(out).unwrap().starts_with("HTTP/1.1 400"));
    }

    /// `POST /api/others/pending` with `body`. Only refusals are asked for here: an answer that
    /// would reach GitHub would run the real `gh`.
    fn push(resident: &Resident, body: &Value) -> (u16, Value) {
        let mut req = request("POST", "/api/others/pending", &[]);
        req.body = body.to_string().into_bytes();
        let mut out = Vec::new();
        route_resident(resident, &req, &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        let status = text.split(' ').nth(1).unwrap().parse().unwrap();
        let body = text.split_once("\r\n\r\n").unwrap().1;
        (status, serde_json::from_str(body).unwrap_or(Value::Null))
    }

    #[test]
    fn putting_drafts_into_a_pending_review_is_refused_before_any_call_to_github() {
        let root = tempfile::tempdir().unwrap();
        let r = resident(root.path());
        // No id, a bad id.
        assert_eq!(push(&r, &json!({})).0, 400);
        assert_eq!(push(&r, &json!({"id": "nope"})).0, 400);
        // A PR adj has no record of.
        assert_eq!(push(&r, &json!({"id": "acme/widget#7"})).0, 404);

        put_record(root.path());
        // A record with no drafts.
        let (status, body) = push(&r, &json!({"id": "acme/widget#7"}));
        assert_eq!(
            (status, body["error"].as_str()),
            (404, Some("there are no drafts to send"))
        );

        // Drafts with nothing that can be sent: a comment on no file, and a blank overall comment.
        let saved = json!({
            "version": 1, "fromSha": null,
            "drafts": [{"key": "p1", "source": "person", "side": "right", "body": "on the PR"}],
            "overall": {"body": "  "}
        });
        assert_eq!(
            ask(
                &r,
                "POST",
                None,
                Some(&json!({"id": "acme/widget#7", "drafts": saved}))
            )
            .0,
            200
        );
        let (status, body) = push(&r, &json!({"id": "acme/widget#7"}));
        assert_eq!(status, 400);
        assert_eq!(body["nothing"], true, "{body}");
    }

    #[test]
    fn stopping_the_code_review_hub_with_none_running_says_so() {
        let sandbox = crate::testing::Sandbox::empty();
        let r = resident(&sandbox.state());
        let req = request("POST", "/api/others/hub/stop", &[]);
        let mut out = Vec::new();
        route_resident(&r, &req, &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text.split(' ').nth(1), Some("200"), "{text}");
        let body: Value = serde_json::from_str(text.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(body, json!({"stopped": true, "wasRunning": false}));
    }

    #[test]
    fn moving_the_code_review_hub_is_refused_before_anything_is_stopped() {
        let sandbox = crate::testing::Sandbox::new(
            r#"{"repos": {}, "terminal": {"preset": "tmux"},
                "agents": {"worker-only": {"runner": "x {prompt}"},
                           "stub": {"runner": "true {prompt}", "hubRunner": "true {name} {prompt}"}}}"#,
        );
        let r = resident(&sandbox.state());
        let moved = |body: &str| {
            let mut req = request("POST", "/api/others/hub/move-agent", &[]);
            req.body = body.as_bytes().to_vec();
            let mut out = Vec::new();
            route_resident(&r, &req, &mut out).unwrap();
            let text = String::from_utf8(out).unwrap();
            let status: u16 = text.split(' ').nth(1).unwrap().parse().unwrap();
            let body: Value = serde_json::from_str(text.split_once("\r\n\r\n").unwrap().1).unwrap();
            (
                status,
                body["error"].as_str().unwrap_or_default().to_string(),
            )
        };
        for body in ["", "{}", r#"{"agent": " "}"#, r#"{"agent": 1}"#] {
            assert_eq!(moved(body).0, 400, "{body}");
        }
        for (agent, why) in [
            ("nobody", "not an agent"),
            ("worker-only", "cannot be a hub"),
        ] {
            let (status, error) = moved(&format!(r#"{{"agent": "{agent}"}}"#));
            assert_eq!(status, 409, "{agent}");
            assert!(error.contains(why), "{error}");
        }
        // Shown stopped on the page, started since: left running.
        let info = crate::kernel::identity::review_hub_at(&sandbox.state());
        let (status, others) = call(&r, "GET", "/api/others");
        assert_eq!(status, 200);
        assert_eq!(others["hub"]["canMove"], true, "{others}");
        assert_eq!(others["hub"]["currentAgent"], Value::Null);
        let agents = others["hub"]["agents"].as_array().unwrap();
        assert!(agents.contains(&json!("codex")) && !agents.contains(&json!("worker-only")));
        crate::registry::claim_hub(
            &sandbox.state(),
            &info.slug,
            &info.hub_name,
            &info.main,
            false,
            None,
            None,
            None,
        )
        .unwrap();
        // An agent whose program is `true`, and a refusal that comes before tmux is asked.
        let (status, error) = moved(r#"{"agent": "stub", "stopped": true}"#);
        assert_eq!(status, 409, "{error}");
        assert!(error.contains("running at this address"), "{error}");
        assert_eq!(moved(r#"{"agent": "stub", "stopped": "yes"}"#).0, 400);
    }

    #[test]
    fn a_sync_body_that_is_not_a_list_of_owners_is_refused_before_anything_runs() {
        let root = tempfile::tempdir().unwrap();
        let r = resident(root.path());
        // Held as a second process would hold it: a body that is taken answers 409 without `gh`.
        let _held = crate::infra::fs::try_lock(&root.path().join("others/sync.lock"))
            .unwrap()
            .unwrap();
        let status = |body: &str| {
            let mut req = request("POST", "/api/others/sync", &[]);
            req.body = body.as_bytes().to_vec();
            let mut out = Vec::new();
            route_resident(&r, &req, &mut out).unwrap();
            let text = String::from_utf8(out).unwrap();
            text.split(' ').nth(1).unwrap().to_string()
        };
        for body in [
            "",
            "{}",
            r#"{"skipOwners": null}"#,
            r#"{"skipOwners": ["Acme"]}"#,
        ] {
            assert_eq!(status(body), "409", "{body}");
        }
        for body in [
            "nope",
            "[]",
            "null",
            r#"{"skipOwners": "acme"}"#,
            r#"{"skipOwners": [1]}"#,
        ] {
            assert_eq!(status(body), "400", "{body}");
        }
    }

    #[test]
    fn one_record_is_served_by_its_id_and_no_record_is_not_a_record_that_cannot_be_read() {
        let root = tempfile::tempdir().unwrap();
        let r = resident(root.path());
        let ask = |id: &str| {
            let mut req = request("GET", "/api/others/record", &[]);
            req.query = vec![("id".to_string(), id.to_string())];
            let mut out = Vec::new();
            route_resident(&r, &req, &mut out).unwrap();
            let text = String::from_utf8(out).unwrap();
            let status: u16 = text.split(' ').nth(1).unwrap().parse().unwrap();
            let body = text.split_once("\r\n\r\n").unwrap().1;
            (
                status,
                serde_json::from_str::<Value>(body).unwrap_or(Value::Null),
            )
        };
        assert_eq!(call(&r, "GET", "/api/others/record").0, 400);
        assert_eq!(ask("nope").0, 400);
        assert_eq!(ask("acme/widget#7").0, 404);

        put_record(root.path());
        let (status, body) = ask("acme/widget#7");
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["id"], "acme/widget#7");
        assert_eq!(body["title"], "t");

        std::fs::write(root.path().join("others/acme~widget~7.json"), "{ broken").unwrap();
        assert_eq!(ask("acme/widget#7").0, 500);
    }

    /// `POST /api/others/reader/close` with `body`.
    fn close(resident: &Resident, body: &Value) -> (u16, Value) {
        let mut req = request("POST", "/api/others/reader/close", &[]);
        req.body = body.to_string().into_bytes();
        let mut out = Vec::new();
        route_resident(resident, &req, &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        let status = text.split(' ').nth(1).unwrap().parse().unwrap();
        let body = text.split_once("\r\n\r\n").unwrap().1;
        (status, serde_json::from_str(body).unwrap_or(Value::Null))
    }

    #[test]
    fn closing_a_reader_answers_by_what_it_came_to() {
        // Nothing here has a process to stop, so a config that cannot be read must not matter.
        // The sandbox also keeps another test's config out.
        let _sandbox = crate::testing::Sandbox::new("{ not json");
        let root = tempfile::tempdir().unwrap();
        let r = resident(root.path());
        assert_eq!(close(&r, &json!({})).0, 400);
        assert_eq!(close(&r, &json!({"id": "nope"})).0, 400);
        // A PR adj has no record of.
        assert_eq!(close(&r, &json!({"id": "acme/widget#7"})).0, 404);

        // A record with no read, so no reader.
        put_record(root.path());
        let (status, body) = close(&r, &json!({"id": "acme/widget#7"}));
        assert_eq!((status, body["why"].as_str()), (409, Some("no-reader")));
        assert!(body["error"].is_string());

        // A reader whose process is gone (a child that has been waited for) is closed and the read
        // stays; a running one would fail.
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let gone = child.id();
        child.wait().unwrap();
        let path = root.path().join("others/acme~widget~7.json");
        let mut record: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        record["ai"] = json!({"status": "ready", "sessionId": "sid-a", "pid": gone,
                              "psStarted": "Thu Oct  1 00:00:02 2026"});
        std::fs::write(&path, record.to_string()).unwrap();
        let (status, body) = close(&r, &json!({"id": "acme/widget#7"}));
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["record"]["ai"]["status"], "ready");
        assert!(body["record"]["ai"]["readerClosedAt"].is_string());
        assert!(body["warning"].is_null());
        // Closed already: nothing open to close.
        assert_eq!(close(&r, &json!({"id": "acme/widget#7"})).0, 409);
    }

    /// Send a handshake to `upgrade_resident` over a real socket and say what came back.
    fn upgrade(resident: &Resident, path: &str, id: Option<&str>) -> Vec<u8> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        let mut req = request("GET", path, &upgrade_headers(None));
        if let Some(id) = id {
            req.query = vec![("id".to_string(), id.to_string())];
        }
        let reader = std::io::BufReader::new(server.try_clone().unwrap());
        upgrade_resident(resident, &req, server, reader).unwrap();
        client.flush().unwrap();
        let mut got = Vec::new();
        client.read_to_end(&mut got).unwrap();
        got
    }

    #[test]
    fn the_reader_terminal_route_refuses_a_bad_id_before_the_handshake() {
        let root = tempfile::tempdir().unwrap();
        let r = resident(root.path());
        for id in [None, Some("not a pr")] {
            let got = String::from_utf8(upgrade(&r, "/api/others/terminal", id)).unwrap();
            assert!(got.starts_with("HTTP/1.1 400"), "{id:?}: {got}");
        }
    }

    #[test]
    fn the_reader_terminal_route_says_why_there_is_no_window_as_a_close_code() {
        let root = tempfile::tempdir().unwrap();
        put_record(root.path());
        let r = resident(root.path());
        r.machine.set(crate::board::MachineChecks {
            checks: Vec::new(),
            tmux: Some((3, 4)),
            config_path: String::new(),
            tmux_backend: true,
            checked_at: 0,
        });
        // A record that nobody asked a read of has no reader: the handshake is accepted, and the
        // socket then closes with 4404 and the reason.
        let got = upgrade(&r, "/api/others/terminal", Some("acme/widget#7"));
        let at = got.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        let frame = &got[at..];
        assert_eq!(frame[0], 0x88);
        assert_eq!(&frame[2..4], &4404u16.to_be_bytes());
        assert_eq!(&frame[4..], b"no reader window for this pull request");
    }
}
