//! Session routes and a Markdown file in a worktree.

use super::super::routes::{Route, SessionAction};
use super::fixtures::*;
use crate::infra::http::Request;

#[test]
fn a_session_route_names_a_session_id_and_an_action() {
    fn method(action: &str) -> &'static str {
        if matches!(
            action,
            "git" | "message" | "talk" | "suggestion" | "skills" | "markdown"
        ) {
            "GET"
        } else {
            "POST"
        }
    }
    fn route(id: String, action: &str) -> Route {
        match action {
            "link" => Route::LinkSession(id),
            "git" => Route::SessionGit(id),
            "message" => Route::SessionMessage(id),
            "talk" => Route::SessionTalk(id),
            "suggestion" => Route::SessionSuggestion(id),
            "skills" => Route::SessionSkills(id),
            "markdown" => Route::SessionMarkdown(id),
            "resume" => Route::Session(id, SessionAction::Resume),
            "restart" => Route::Session(id, SessionAction::Restart),
            "open" => Route::Session(id, SessionAction::Open),
            "checkpoint-close" => Route::Session(id, SessionAction::CheckpointClose),
            "start-from-checkpoint" => Route::Session(id, SessionAction::StartFromCheckpoint),
            "move-agent" => Route::Session(id, SessionAction::MoveAgent),
            "keep" => Route::KeepSession(id),
            "prompt" => Route::AnswerPrompt(id),
            _ => Route::Session(id, SessionAction::CleanUp),
        }
    }
    for action in [
        "link",
        "git",
        "message",
        "talk",
        "suggestion",
        "skills",
        "markdown",
        "resume",
        "restart",
        "open",
        "cleanup",
        "keep",
        "prompt",
        "checkpoint-close",
        "start-from-checkpoint",
        "move-agent",
    ] {
        let method = method(action);
        assert_eq!(
            parsed(method, &format!("/api/sessions/worker-x/{action}")),
            Ok(Some(route("worker-x".into(), action))),
            "{action}"
        );
        // As `encodeURIComponent` sends an id with a slash or a space in it.
        assert_eq!(
            parsed(method, &format!("/api/sessions/worker-a%2Fb%20c/{action}")),
            Ok(Some(route("worker-a/b c".into(), action))),
            "{action}"
        );
        assert!(
            parsed(method, &format!("/api/sessions/%FF/{action}")).is_err(),
            "{action}"
        );
        for other in [
            format!("/api/sessions//{action}"),
            format!("/api/sessions/a/b/{action}"),
            format!("/api/sessions/worker-x/{action}/x"),
        ] {
            for method in ["GET", "POST"] {
                assert_eq!(parsed(method, &other), Ok(None), "{method} {other}");
            }
        }
        let task_path = format!("/api/tasks/x/{action}");
        assert_eq!(parsed("GET", &task_path), Ok(None), "{task_path}");
        assert_eq!(
            parsed("POST", &task_path),
            Ok(Some(Route::UpdateTask(action.into()))),
            "{task_path}"
        );
    }
    assert_eq!(parsed("GET", "/api/sessions"), Ok(None));
    assert_eq!(
        parsed("POST", "/api/sessions"),
        Ok(Some(Route::StartSession))
    );
    // An action is not another's route, and the terminal is not one of these.
    assert_eq!(parsed("POST", "/api/sessions/worker-x/git"), Ok(None));
    assert_eq!(parsed("POST", "/api/sessions/worker-x/message"), Ok(None));
    assert_eq!(parsed("POST", "/api/sessions/worker-x/talk"), Ok(None));
    assert_eq!(parsed("POST", "/api/sessions/worker-x/markdown"), Ok(None));
    assert_eq!(
        parsed("POST", "/api/sessions/worker-x/terminal"),
        Ok(Some(Route::Terminal("worker-x".into())))
    );
    assert_eq!(parsed("POST", "/api/sessions/worker-x/remove"), Ok(None));
}

// ── a Markdown file in a session's worktree ──

#[cfg(unix)]
mod session_markdown {
    use super::*;

    /// A board whose one worker session, `worker-main`, runs in the repository's own checkout:
    /// the worktree the file requests are read under, which is returned with it.
    fn board_with_worker(
        sandbox: &crate::testing::Sandbox,
        resident: bool,
    ) -> (crate::board::Server, std::path::PathBuf, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().canonicalize().unwrap().join("repo");
        std::fs::create_dir_all(&main).unwrap();
        crate::testing::init_repo(&main, "main");
        let record = crate::registry::worker_record_path(&main);
        std::fs::create_dir_all(record.parent().unwrap()).unwrap();
        std::fs::write(
            &record,
            serde_json::json!({"pid": std::process::id()}).to_string(),
        )
        .unwrap();
        let repo = crate::kernel::identity::RepoInfo {
            main: main.to_string_lossy().to_string(),
            nwo: "acme/widget".to_string(),
            repo: "widget".to_string(),
            hub: None,
            slug: "acme-widget".to_string(),
            hub_name: "adjutant-acme-widget".to_string(),
            nwo_source: "dirname",
        };
        let server = crate::board::Server {
            ctx: crate::registry::context_at(repo, sandbox.state()).unwrap(),
            token: "secret".to_string(),
            port: 0,
            resident,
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
        };
        (server, main, dir)
    }

    fn markdown_request(id: &str, path: Option<&str>, headers: &[(&str, &str)]) -> Request {
        let mut req = request("GET", &format!("/api/sessions/{id}/markdown"), headers);
        req.query = path
            .map(|p| vec![("path".to_string(), p.to_string())])
            .unwrap_or_default();
        req
    }

    #[test]
    fn the_markdown_route_is_the_residents_and_names_a_session() {
        assert_eq!(
            parsed("GET", "/api/sessions/worker-a%2Fb/markdown"),
            Ok(Some(Route::SessionMarkdown("worker-a/b".to_string())))
        );
        assert!(Route::<String>::SessionMarkdown("w".to_string()).resident_only());
    }

    #[test]
    fn a_board_that_is_not_the_resident_has_no_such_route() {
        let sandbox = crate::testing::Sandbox::empty();
        let (server, main, _dir) = board_with_worker(&sandbox, false);
        std::fs::write(main.join("a.md"), "# a").unwrap();
        let (status, _, body) = answered(
            &server,
            &markdown_request("worker-main", Some("a.md"), &TOKEN_HEADER),
        );
        assert_eq!(status, "HTTP/1.1 404 Not Found");
        assert!(body.contains("no such route"), "{body}");
    }

    #[test]
    fn the_exchange_route_shows_a_worker_its_own_side_and_keeps_names_after_release() {
        let sandbox = crate::testing::Sandbox::empty();
        let (server, _main, _dir) = board_with_worker(&sandbox, false);
        assert_eq!(
            parsed("GET", "/api/sessions/worker-a%2Fb/exchange"),
            Ok(Some(Route::SessionExchange("worker-a/b".to_string())))
        );
        assert!(!Route::<String>::SessionExchange("w".to_string()).resident_only());

        let get = |after: Option<&str>| {
            let mut req = request("GET", "/api/sessions/worker-main/exchange", &TOKEN_HEADER);
            if let Some(a) = after {
                req.query = vec![("after".to_string(), a.to_string())];
            }
            let (status, _, body) = answered(&server, &req);
            (
                status,
                serde_json::from_str::<serde_json::Value>(&body).unwrap(),
            )
        };
        let state = sandbox.state();
        std::fs::create_dir_all(state.join("exchange")).unwrap();
        // Keyed by the slug the server works out for its own board.
        let slug = crate::kernel::identity::slug_for("acme/widget", None);
        let own = format!("task:{slug}/t1");
        let now = crate::infra::clock::now_secs();
        let line = |seq: u64, worker: &str, persona: &str| {
            serde_json::json!({
                "seq": seq, "at": now, "dir": "toHub", "event": "message", "kind": "answer",
                "subject": "s", "worker": worker, "workerPersona": persona,
            })
            .to_string()
        };
        std::fs::write(
            state.join("exchange").join(format!("{slug}.jsonl")),
            format!(
                "{}\n{}\n",
                line(1, &own, "builtin:2"),
                line(2, "task:other/t9", "builtin:3")
            ),
        )
        .unwrap();
        std::fs::write(
            crate::registry::worker_record_path(&_main),
            serde_json::json!({"pid": std::process::id(), "task": "t1"}).to_string(),
        )
        .unwrap();

        // Mode off: nothing is shown.
        std::fs::write(state.join("personas.json"), r#"{"enabled": false}"#).unwrap();
        let (status, body) = get(None);
        assert_eq!(status, "HTTP/1.1 200 OK");
        assert_eq!(body["entries"], serde_json::json!([]));

        // Nobody holds a persona any more: the entry's recorded one names it.
        std::fs::write(state.join("personas.json"), r#"{"enabled": true}"#).unwrap();
        let (_, first) = get(None);
        assert_eq!(first["entries"].as_array().unwrap().len(), 1, "{first}");
        assert_eq!(first["last"], 2);
        assert_eq!(first["owner"], format!("{own} hub-closed"));
        assert_eq!(first["entries"][0]["workerPersona"], "builtin:2");
        assert_eq!(first["cards"]["builtin:2"]["name"], "すずり");
        assert_eq!(first["personas"][own.as_str()]["name"], "すずり");
        // No record of the task, so no title.
        assert_eq!(first["tasks"], serde_json::json!({}));
        let mut task = crate::task::Task::new(
            "t1".to_string(),
            crate::task::Kind::Start,
            "Fix the list".to_string(),
            crate::task::DoneWhen::Pr,
            "20261001T000000Z",
        );
        task.status = crate::task::Status::Dispatched;
        let record = state.join("tasks").join(&slug).join("t1.json");
        std::fs::create_dir_all(record.parent().unwrap()).unwrap();
        std::fs::write(&record, serde_json::to_string(&task).unwrap()).unwrap();

        // The owner has another persona now: the next answer still has the recorded one's card.
        std::fs::write(
            state.join("personas.json"),
            serde_json::json!({"enabled": true, "assignments": {own.as_str(): "builtin:0"}})
                .to_string(),
        )
        .unwrap();
        let (_, body) = get(Some("2"));
        assert_eq!(body["entries"], serde_json::json!([]));
        assert_eq!(body["personas"][own.as_str()]["name"], "どんぐり");
        assert_eq!(body["cards"]["builtin:2"]["name"], "すずり");
        assert_eq!(body["tasks"][own.as_str()], "Fix the list", "{body}");
        assert_eq!(get(Some("x")).0, "HTTP/1.1 400 Bad Request");

        // With a folder of the person's own as the pool, a built-in name recorded before is still
        // shown.
        let faces = tempfile::tempdir().unwrap();
        std::fs::write(
            std::env::var("ADJUTANT_CONFIG").unwrap(),
            serde_json::json!({"personaDir": faces.path()}).to_string(),
        )
        .unwrap();
        let (_, body) = get(None);
        assert_eq!(body["cards"]["builtin:2"]["name"], "すずり", "{body}");

        // A folder that cannot be used hides every name, the recorded built-in ones too.
        std::fs::write(
            std::env::var("ADJUTANT_CONFIG").unwrap(),
            serde_json::json!({"personaDir": "relative"}).to_string(),
        )
        .unwrap();
        let (_, body) = get(None);
        assert_eq!(body["cards"], serde_json::json!({}), "{body}");
        assert_eq!(body["personas"], serde_json::json!({}), "{body}");

        // The directory goes on to another task: the answer says it is for other work.
        std::fs::write(
            crate::registry::worker_record_path(&_main),
            serde_json::json!({"pid": std::process::id(), "task": "t2"}).to_string(),
        )
        .unwrap();
        let (_, body) = get(Some("2"));
        assert_eq!(
            body["owner"],
            format!("task:{slug}/t2 hub-closed"),
            "{body}"
        );
        let (_, body) = get(None);
        assert_eq!(body["entries"], serde_json::json!([]));
    }

    #[test]
    fn each_exchange_entry_is_in_at_most_one_view_and_in_one_while_its_worktree_stays() {
        let sandbox = crate::testing::Sandbox::empty();
        let (server, main, dir) = board_with_worker(&sandbox, false);
        let state = sandbox.state();
        let faces = dir.path().join("faces");
        std::fs::create_dir_all(&faces).unwrap();
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&[0; 16]);
        for file in ["01.png", "02.png", "03.png"] {
            std::fs::write(faces.join(file), &png).unwrap();
        }
        std::fs::write(
            faces.join("personas.json"),
            serde_json::json!([
                {"file": "01.png", "name": "a", "character": "Calm."},
                {"file": "02.png", "name": "b", "character": "Brisk."},
                {"file": "03.png", "name": "c"},
            ])
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            std::env::var("ADJUTANT_CONFIG").unwrap(),
            serde_json::json!({"personaDir": faces}).to_string(),
        )
        .unwrap();

        let slug = crate::kernel::identity::slug_for("acme/widget", None);
        let own = format!("task:{slug}/t1");
        let other = format!("task:{slug}/t9");
        std::fs::create_dir_all(&state).unwrap();
        let assign = |hub: &str, worker: &str| {
            std::fs::write(
                state.join("personas.json"),
                serde_json::json!({"enabled": true, "assignments": {
                    format!("hub:{slug}"): hub,
                    own.as_str(): worker,
                    other.as_str(): "file:02.png",
                }})
                .to_string(),
            )
            .unwrap();
        };
        assign("file:01.png", "file:02.png");

        let worker_of = |worktree: &std::path::Path, task: &str| {
            let record = crate::registry::worker_record_path(worktree);
            std::fs::create_dir_all(record.parent().unwrap()).unwrap();
            std::fs::write(
                record,
                serde_json::json!({"pid": std::process::id(), "task": task}).to_string(),
            )
            .unwrap();
        };
        worker_of(&main, "t1");
        let git = |args: &[&str]| {
            let out = crate::infra::git::git(args, Some(&main)).unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        git(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "commit",
            "--allow-empty",
            "-qm",
            "x",
        ]);
        let linked = dir.path().canonicalize().unwrap().join("wt");
        git(&["worktree", "add", "-q", linked.to_str().unwrap()]);
        worker_of(&linked, "t9");
        // The key the linked worker held before its task was linked to it.
        std::fs::write(
            linked.join(".claude").join("adjutant-session.json"),
            serde_json::json!({"sessionId": "s", "personaKey": "worker:old"}).to_string(),
        )
        .unwrap();

        // (dir, event, kind, subject, reply), each said by every worker: `shapes` adds the worker.
        let shapes: Vec<_> = [
            ("toWorker", "handover", "handover", "t", false),
            ("toHub", "phase", "phase", "plan", false),
            ("toHub", "message", "answer", "s", false),
            ("toHub", "message", "done", "s", false),
            ("toWorker", "message", "tell", "[question q] s", false),
            ("toWorker", "message", "tell", "[ack] s", false),
            ("toWorker", "message", "tell", "s", false),
            ("toWorker", "message", "tell", "s", true),
            ("toWorker", "ack", "answer", "s", false),
            ("toWorker", "ack", "done", "s", false),
        ]
        .into_iter()
        .flat_map(|(dir, event, kind, subject, reply)| {
            [
                Some(own.as_str()),
                Some(other.as_str()),
                Some("worker:old"),
                Some("task:another-board/t1"),
                None,
            ]
            .map(|worker| (dir, event, kind, subject, reply, worker))
        })
        .collect();
        let now = crate::infra::clock::now_secs();
        let log: String = shapes
            .iter()
            .enumerate()
            .map(|(i, (dir, event, kind, subject, reply, worker))| {
                let entry = serde_json::json!({
                    "seq": i + 1, "at": now, "dir": dir, "event": event, "kind": kind,
                    "subject": subject, "reply": reply, "worker": worker,
                });
                format!("{entry}\n")
            })
            .collect();
        std::fs::create_dir_all(state.join("exchange")).unwrap();
        std::fs::write(state.join("exchange").join(format!("{slug}.jsonl")), log).unwrap();

        let view = |id: &str| {
            let read = crate::board::view::session_exchange_of(&server, id, 0).unwrap();
            let seqs: std::collections::BTreeSet<u64> =
                read.entries.iter().map(|e| e.seq).collect();
            (seqs, read.owner)
        };
        let linked_id = || {
            let (sessions, _) =
                crate::board::view::board_sessions(&server, &crate::board::settings_now(&server));
            sessions
                .into_iter()
                .find(|s| s.kind != "hub" && s.worktree == linked.to_string_lossy())
                .unwrap()
                .id
        };
        // Every entry is in the hub's view or in exactly one of the views of `workers`.
        let exactly_one = |workers: &[&str]| {
            let mut all: Vec<u64> = view("hub").0.into_iter().collect();
            for id in workers {
                all.extend(view(id).0);
            }
            all.sort_unstable();
            assert_eq!(all, (1..=shapes.len() as u64).collect::<Vec<_>>());
        };
        let has = |id: &str, worker: Option<&str>| {
            let seqs = view(id).0;
            shapes
                .iter()
                .enumerate()
                .filter(|(i, shape)| shape.5 == worker && seqs.contains(&(*i as u64 + 1)))
                .count()
        };

        let wt = linked_id();
        exactly_one(&["worker-main", &wt]);
        // The channels as they are: the hub's has what a worker raised and the replies to it.
        assert_eq!(has("hub", Some(&own)), 4);
        assert_eq!(has("worker-main", Some(&own)), 6);
        assert_eq!(has(&wt, Some("worker:old")), 6);
        assert_eq!(has("hub", None), 10);
        // A worker of another board reads that board's log, and so never this one.
        assert_eq!(has("hub", Some("task:another-board/t1")), 10);
        let owner = view("hub").1;
        assert_eq!(owner, format!("{own} {other} worker:old"));

        // A name is enough to open a view: a persona with no character changes nothing.
        assign("file:03.png", "file:01.png");
        exactly_one(&["worker-main", &wt]);
        assert_eq!(view("hub").1, format!("{own} {other} worker:old"));
        assert_eq!(view("worker-main").1, own);

        // A worker with no name has no view to open, so the hub's has all of its entries.
        assign("file:01.png", "none");
        exactly_one(&[&wt]);
        assert_eq!(has("hub", Some(&own)), 10);
        assert_eq!(view("hub").1, format!("{other} worker:old unopened:{own}"));
        assign("file:01.png", "file:02.png");

        // Nor has one on an agent whose conversation the board cannot read, named or not.
        std::fs::write(
            crate::registry::worker_record_path(&main),
            serde_json::json!({"pid": std::process::id(), "task": "t1", "agent": "my-wrapper"})
                .to_string(),
        )
        .unwrap();
        exactly_one(&[&wt]);
        assert_eq!(view("hub").1, format!("{other} worker:old unopened:{own}"));
        worker_of(&main, "t1");
        // The same when nothing recorded the program and the config names such an agent, for the
        // workers (none recorded theirs) and for a hub that is stopped.
        let config = std::env::var("ADJUTANT_CONFIG").unwrap();
        let known = std::fs::read_to_string(&config).unwrap();
        let mut wrapped: serde_json::Value = serde_json::from_str(&known).unwrap();
        wrapped["defaults"] = serde_json::json!({
            "agentRunner": "my-wrapper {prompt}", "hubRunner": "my-wrapper {name}",
        });
        std::fs::write(&config, wrapped.to_string()).unwrap();
        assert_eq!(
            view("hub").1,
            format!("unopened:{own} unopened:{other} unopened:worker:old")
        );
        assert_eq!(view("worker-main").1, format!("{own} hub-closed"));
        std::fs::write(&config, known).unwrap();

        // A hub with no name has no view to open, so a worker's has its own of both channels.
        assign("none", "file:02.png");
        assert_eq!(has("worker-main", Some(&own)), 10);
        assert_eq!(has(&wt, Some(&other)), 10);
        assert_eq!(view("worker-main").1, format!("{own} hub-closed"));
        assign("file:01.png", "file:02.png");

        // A worker that went on to another hub of the repository reads that hub's log.
        std::fs::write(
            crate::registry::worker_record_path(&linked),
            serde_json::json!({"pid": std::process::id(), "task": "t9", "hub": "elsewhere"})
                .to_string(),
        )
        .unwrap();
        assert_eq!(has("hub", Some("worker:old")), 10);
        worker_of(&linked, "t9");

        git(&["worktree", "remove", "--force", linked.to_str().unwrap()]);
        // What was in the removed worker's channel by rule went with it: the hub's view has what
        // was its own and the tell that nothing places.
        let (hubs, owner) = view("hub");
        for (i, (_, event, kind, subject, reply, worker)) in shapes.iter().enumerate() {
            if *worker != Some(other.as_str()) && *worker != Some("worker:old") {
                continue;
            }
            let in_hub = (*event == "message" && *kind == "done")
                || (*event == "ack" && *kind == "done")
                || *subject == "[ack] s"
                || *reply
                || (*event == "message" && *kind == "tell" && *subject == "s");
            assert_eq!(
                hubs.contains(&(i as u64 + 1)),
                in_hub,
                "{event} {kind} {subject} {reply} {worker:?}"
            );
        }
        assert_eq!(has("hub", Some(&other)), 5);
        assert_eq!(has("hub", Some("worker:old")), 5);
        assert_eq!(has("hub", Some(&own)), 4);
        assert_eq!(has("hub", None), 10);
        assert_eq!(owner, own);
    }

    #[test]
    fn a_worker_is_told_the_hand_over_line_of_its_task() {
        let sandbox = crate::testing::Sandbox::empty();
        let (_server, main, _dir) = board_with_worker(&sandbox, false);
        std::fs::write(
            crate::registry::worker_record_path(&main),
            serde_json::json!({"pid": std::process::id(), "task": "t1"}).to_string(),
        )
        .unwrap();
        let context_of_hub = |hub: Option<&str>| {
            let repo = crate::kernel::identity::resolve_in(Some(&main), None, hub).unwrap();
            crate::registry::context_at(repo, sandbox.state()).unwrap()
        };
        let (own, other) = (context_of_hub(None), context_of_hub(Some("other")));
        let slug = own.repo.slug.clone();
        let state = sandbox.state();
        std::fs::create_dir_all(state.join("exchange")).unwrap();
        let enabled = |on: bool| {
            std::fs::write(
                state.join("personas.json"),
                serde_json::json!({"enabled": on, "assignments": {
                    format!("hub:{slug}"): "builtin:1",
                    format!("hub:{}", other.repo.slug): "builtin:3",
                }})
                .to_string(),
            )
            .unwrap();
        };
        let handed = |seq: u64, line: Option<&str>| {
            let entry = serde_json::json!({
                "seq": seq, "at": crate::infra::clock::now_secs(), "dir": "toWorker",
                "event": "handover", "worker": format!("task:{slug}/t1"), "line": line,
            });
            std::fs::write(
                state.join("exchange").join(format!("{slug}.jsonl")),
                format!("{entry}\n"),
            )
            .unwrap();
        };
        let roster = || crate::board::view::persona_roster(&own, Some(&main));
        enabled(true);
        handed(1, Some("yours"));
        assert_eq!(roster()["hub"]["handOverLine"], "yours", "{}", roster());
        // Asked about another hub, its answer does not carry this one's line.
        let elsewhere = crate::board::view::persona_roster(&other, Some(&main));
        assert!(elsewhere["hub"].is_object(), "{elsewhere}");
        assert!(elsewhere["hub"].get("handOverLine").is_none());
        handed(2, None);
        assert!(roster()["hub"].get("handOverLine").is_none());
        handed(3, Some("yours"));
        enabled(false);
        assert_eq!(roster(), serde_json::json!({"enabled": false}));
    }

    #[test]
    fn the_talk_route_refuses_bad_after_before_lookup_and_returns_entries_with_failed_bool() {
        use crate::registry::{AgentEvent, HookEvent, record_agent_event};
        let sandbox = crate::testing::Sandbox::empty();
        let (server, main, _dir) = board_with_worker(&sandbox, false);
        std::fs::write(
            main.join(".claude").join("adjutant-session.json"),
            serde_json::json!({"sessionId": "agent-http-1"}).to_string(),
        )
        .unwrap();

        let talk_req = |id: &str, after: Option<&str>| {
            let mut req = request("GET", &format!("/api/sessions/{id}/talk"), &TOKEN_HEADER);
            if let Some(a) = after {
                req.query = vec![("after".to_string(), a.to_string())];
            }
            req
        };

        // Invalid `after` is refused before any session lookup (even for a missing session).
        for bad in ["abc", "-1", "+1", "1.5"] {
            let (status, _, body) = answered(&server, &talk_req("worker-nope", Some(bad)));
            assert_eq!(status, "HTTP/1.1 400 Bad Request", "{bad}");
            assert!(
                body.contains("after must be a whole number"),
                "{bad}: {body}"
            );
        }

        let at = crate::infra::clock::now_secs();
        let ev = |hook: HookEvent, summary: Option<&str>| AgentEvent {
            agent: "claude".to_string(),
            session_id: "agent-http-1".to_string(),
            hook,
            agent_id: None,
            agent_type: None,
            cwd: Some(main.to_string_lossy().to_string()),
            summary: summary.map(str::to_string),
            pid: Some(std::process::id()),
            config_dir: None,
            turn_texts: Vec::new(),
            prompt_id: None,
            at,
        };
        record_agent_event(
            &sandbox.state(),
            &ev(
                HookEvent::UserPromptSubmit {
                    typed: true,
                    prompt: Some("Run tests".to_string()),
                },
                None,
            ),
        )
        .unwrap();
        record_agent_event(
            &sandbox.state(),
            &ev(HookEvent::PostToolUseFailure, Some("Bash: cargo test")),
        )
        .unwrap();

        let seq1 = (at.max(0) as u64).max(1);
        let seq2 = seq1 + 1;

        // Absent and blank `after` both read from 0; `failed` is always present as a bool.
        for after in [None, Some(""), Some("  ")] {
            let (status, _, body) = answered(&server, &talk_req("worker-main", after));
            assert_eq!(status, "HTTP/1.1 200 OK", "{after:?}");
            let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert_eq!(parsed["sessionId"], "agent-http-1");
            assert_eq!(parsed["last"], seq2);
            let now = parsed["now"].as_i64().expect("now must be an integer");
            let here = crate::infra::clock::now_secs();
            assert!((here - now).abs() <= 5, "now {now} far from {here}");
            let entries = parsed["entries"].as_array().unwrap();
            assert_eq!(entries.len(), 2);
            assert_eq!(entries[0]["seq"], seq1);
            assert_eq!(entries[0]["kind"], "prompt");
            assert_eq!(entries[0]["text"], "Run tests");
            assert_eq!(entries[0]["failed"], serde_json::json!(false));
            assert!(entries[0].get("notice").is_none());
            assert_eq!(entries[1]["seq"], seq2);
            assert_eq!(entries[1]["kind"], "tool");
            assert_eq!(entries[1]["failed"], serde_json::json!(true));
        }

        let after_first = seq1.to_string();
        let (status, _, body) = answered(&server, &talk_req("worker-main", Some(&after_first)));
        assert_eq!(status, "HTTP/1.1 200 OK");
        let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(parsed["last"], seq2);
        assert_eq!(parsed["entries"].as_array().unwrap().len(), 1);
        assert_eq!(parsed["entries"][0]["seq"], seq2);

        // adjutant's own startup prompt comes back as a notice that says so.
        record_agent_event(
            &sandbox.state(),
            &ev(
                HookEvent::UserPromptSubmit {
                    typed: true,
                    prompt: Some(crate::kernel::runner::WORKER_STARTUP_PROMPT.to_string()),
                },
                None,
            ),
        )
        .unwrap();
        let after_second = seq2.to_string();
        let (status, _, body) = answered(&server, &talk_req("worker-main", Some(&after_second)));
        assert_eq!(status, "HTTP/1.1 200 OK");
        let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
        let entries = parsed["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["kind"], "notice");
        assert_eq!(entries[0]["notice"], "started");
    }

    #[test]
    fn a_file_is_read_only_when_the_token_is_a_header() {
        let sandbox = crate::testing::Sandbox::empty();
        let (server, main, _dir) = board_with_worker(&sandbox, true);
        std::fs::create_dir_all(main.join("docs")).unwrap();
        std::fs::write(main.join("docs/a.md"), "# a").unwrap();
        let mut by_query = markdown_request("worker-main", Some("docs/a.md"), &[]);
        by_query
            .query
            .push(("token".to_string(), "secret".to_string()));
        let (status, _, body) = answered(&server, &by_query);
        assert_eq!(status, "HTTP/1.1 403 Forbidden");
        assert!(body.contains("through the board page"), "{body}");
        let (status, _, body) = answered(
            &server,
            &markdown_request("worker-main", Some("docs/a.md"), &TOKEN_HEADER),
        );
        assert_eq!(status, "HTTP/1.1 200 OK");
        let got: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(got["path"], "docs/a.md");
        assert_eq!(got["text"], "# a");
        assert!(got["modified"].is_number(), "{body}");
    }

    #[test]
    fn each_refusal_has_its_own_status_and_words() {
        let sandbox = crate::testing::Sandbox::empty();
        let (server, main, dir) = board_with_worker(&sandbox, true);
        std::fs::write(main.join("big.md"), vec![b'a'; (1 << 20) + 1]).unwrap();
        std::fs::write(main.join("bad.md"), [0xff, 0xfe]).unwrap();
        std::fs::write(main.join("note.txt"), "x").unwrap();
        std::fs::create_dir_all(main.join("dir.md")).unwrap();
        std::fs::write(dir.path().join("out.md"), "x").unwrap();
        let out = dir.path().join("out.md");
        let out = out.to_str().unwrap();
        // (session, path, status, words in `error`, `reason`)
        let cases = [
            (
                "worker-nope",
                Some("a.md"),
                "404 Not Found",
                "no such session",
                Some("no-session"),
            ),
            (
                "worker-main",
                Some("none.md"),
                "404 Not Found",
                "no such file",
                Some("not-found"),
            ),
            (
                "worker-main",
                None,
                "400 Bad Request",
                "path is required",
                None,
            ),
            (
                "worker-main",
                Some("note.txt"),
                "400 Bad Request",
                "only .md",
                Some("not-markdown"),
            ),
            (
                "worker-main",
                Some(out),
                "403 Forbidden",
                "outside this session's worktree",
                Some("outside"),
            ),
            (
                "worker-main",
                Some("dir.md"),
                "400 Bad Request",
                "not a regular file",
                Some("not-regular"),
            ),
            (
                "worker-main",
                Some("big.md"),
                "413 Payload Too Large",
                "larger than 1 MiB",
                Some("too-large"),
            ),
            (
                "worker-main",
                Some("bad.md"),
                "400 Bad Request",
                "not UTF-8",
                Some("not-utf8"),
            ),
        ];
        for (id, path, status, words, reason) in cases {
            let (got, _, body) = answered(&server, &markdown_request(id, path, &TOKEN_HEADER));
            assert_eq!(got, format!("HTTP/1.1 {status}"), "{id} {path:?}: {body}");
            let json: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert!(
                json["error"].as_str().unwrap().contains(words),
                "{id} {path:?}: {body}"
            );
            assert_eq!(json["reason"].as_str(), reason, "{id} {path:?}: {body}");
        }
    }

    /// The request as the socket reader parses it, so that the query is decoded as it is for a browser's.
    fn read_raw(raw: &str) -> Request {
        crate::infra::http::read_request(&mut std::io::BufReader::new(raw.as_bytes()))
            .unwrap()
            .unwrap()
    }

    #[test]
    fn a_path_with_a_replacement_character_is_refused_before_any_lookup() {
        let sandbox = crate::testing::Sandbox::empty();
        let (server, main, _dir) = board_with_worker(&sandbox, true);
        // A file really named with U+FFFD, which `%FF` decodes to (the decoding is lossy): it is refused too, as the two cannot be told apart.
        std::fs::write(main.join("\u{FFFD}.md"), "x").unwrap();
        std::fs::write(main.join("設計.md"), "y").unwrap();
        let get = |path: &str| {
            let raw = format!(
                "GET /api/sessions/worker-main/markdown?path={path} HTTP/1.1\r\nX-Adjutant-Token: secret\r\n\r\n"
            );
            answered(&server, &read_raw(&raw))
        };
        for bad in ["%FF.md", "a%C3.md", "%EF%BF%BD.md"] {
            let (status, _, body) = get(bad);
            assert_eq!(status, "HTTP/1.1 400 Bad Request", "{bad}: {body}");
            let json: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert_eq!(json["reason"], "bad-path", "{bad}");
        }
        // A name in UTF-8 is read.
        assert_eq!(get("%E8%A8%AD%E8%A8%88.md").0, "HTTP/1.1 200 OK");
    }

    #[test]
    fn a_refused_token_has_no_reason_so_the_page_cannot_word_it_as_a_file_refusal() {
        let sandbox = crate::testing::Sandbox::empty();
        let (server, _main, _dir) = board_with_worker(&sandbox, true);
        let (status, _, body) =
            answered(&server, &markdown_request("worker-main", Some("a.md"), &[]));
        assert_eq!(status, "HTTP/1.1 403 Forbidden");
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert!(json.get("reason").is_none(), "{body}");
    }
}

// ── moving a session to another agent ──

#[test]
fn a_move_body_is_refused_before_the_session_is_looked_up() {
    let sandbox = crate::testing::Sandbox::new(r#"{"repos": {}}"#);
    let (server, _) = board_with_report(&sandbox, "");
    for (body, expected) in [
        ("[]", "expected an object"),
        ("{}", "agent is required"),
        (r#"{"agent": 1}"#, "agent has to be a string"),
        (
            r#"{"agent": "codex", "save": "yes"}"#,
            "save has to be true or false",
        ),
    ] {
        let err = super::super::sessions::move_agent_session(&server, "worker-x", body.as_bytes())
            .unwrap_err();
        assert!(err.contains(expected), "{body}: {err}");
    }
}
