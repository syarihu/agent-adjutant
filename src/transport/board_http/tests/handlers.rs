//! Hub and task routes and the handlers behind them.

use super::super::routes::{HubAction, Route};
use super::fixtures::*;

#[test]
fn a_hub_route_names_an_id_and_an_action() {
    fn route(path: &str) -> Option<(String, HubAction)> {
        match parsed("POST", path) {
            Ok(Some(Route::Hub(id, action))) => Some((id, action)),
            _ => None,
        }
    }
    assert_eq!(
        route("/api/hubs/hub/start"),
        Some(("hub".into(), HubAction::Start))
    );
    assert_eq!(
        route("/api/hubs/hub-wid-957/stop"),
        Some(("hub-wid-957".into(), HubAction::Stop))
    );
    // As `encodeURIComponent` sends them.
    assert_eq!(
        route("/api/hubs/hub-foo%2Fbar/start"),
        Some(("hub-foo/bar".into(), HubAction::Start))
    );
    assert_eq!(
        route("/api/hubs/hub-%E8%A6%AA%20%E3%82%AD%E3%83%BC/stop"),
        Some(("hub-親 キー".into(), HubAction::Stop))
    );
    assert_eq!(
        route("/api/hubs/hub-wid-957/close"),
        Some(("hub-wid-957".into(), HubAction::Close))
    );
    assert_eq!(
        route("/api/hubs/hub-wid-957/reset"),
        Some(("hub-wid-957".into(), HubAction::Reset))
    );
    assert_eq!(
        route("/api/hubs/hub-wid-957/restart"),
        Some(("hub-wid-957".into(), HubAction::Restart))
    );
    assert_eq!(
        route("/api/hubs/hub/hand-over"),
        Some(("hub".into(), HubAction::HandOver))
    );
    assert_eq!(
        route("/api/hubs/hub-wid-957/hand-over-cancel"),
        Some(("hub-wid-957".into(), HubAction::HandOverCancel))
    );
    assert_eq!(
        route("/api/hubs/hub-wid-957/move-agent"),
        Some(("hub-wid-957".into(), HubAction::MoveAgent))
    );
    assert_eq!(
        route("/api/hubs/a+b/start"),
        Some(("a+b".into(), HubAction::Start))
    );
    // An encoding that is wrong is the caller's mistake to be told, not another route.
    for bad in [
        "/api/hubs/hub-%zz/start",
        "/api/hubs/hub-%2/start",
        "/api/hubs/%FF/start",
    ] {
        assert!(parsed("POST", bad).is_err(), "{bad}");
    }
    for refused in [
        "/api/hubs/hub/rewind",
        "/api/hubs//start",
        "/api/hubs/a/b/start",
        "/api/hubs/hub",
    ] {
        assert_eq!(parsed("POST", refused), Ok(None), "{refused}");
    }
    assert_eq!(
        parsed("POST", "/api/tasks/hub/start"),
        Ok(Some(Route::UpdateTask("start".into())))
    );
    // The hub actions are posts.
    assert_eq!(parsed("GET", "/api/hubs/hub/start"), Ok(None));
}

#[test]
fn a_task_route_names_a_task_id() {
    assert_eq!(
        parsed("GET", "/api/tasks/t1/history"),
        Ok(Some(Route::TaskHistory("t1".into())))
    );
    assert_eq!(
        parsed("GET", "/api/tasks/t1/diff"),
        Ok(Some(Route::TaskDiff("t1".into())))
    );
    assert_eq!(
        parsed("GET", "/api/tasks/a%2Fb/diff"),
        Ok(Some(Route::TaskDiff("a%2Fb".into())))
    );
    assert_eq!(
        parsed("GET", "/api/tasks//diff"),
        Err("no such task".to_string())
    );
    assert_eq!(parsed("GET", "/api/tasks/a/b/diff"), Ok(None));
    for bad in ["/api/tasks//history", "/api/tasks/a/b/history"] {
        assert_eq!(parsed("GET", bad), Err("no such task".to_string()), "{bad}");
    }
    assert_eq!(parsed("GET", "/api/tasks/t1"), Ok(None));
    // The id is the segment as written, never decoded.
    assert_eq!(
        parsed("GET", "/api/tasks/a%2Fb/history"),
        Ok(Some(Route::TaskHistory("a%2Fb".into())))
    );
    assert_eq!(
        parsed("POST", "/api/tasks/a/b"),
        Ok(Some(Route::UpdateTask("b".into())))
    );
    assert_eq!(
        parsed("POST", "/api/worktrees/a/b"),
        Ok(Some(Route::Worktree("b".into())))
    );
}

#[test]
fn the_task_read_routes_come_before_the_task_update() {
    assert_eq!(
        parsed("GET", "/api/tasks/t1/ai"),
        Ok(Some(Route::TaskRead("t1".into())))
    );
    assert_eq!(
        parsed("POST", "/api/tasks/t1/ai"),
        Ok(Some(Route::AskTaskRead("t1".into())))
    );
    // The id is the segment as written, never decoded.
    assert_eq!(
        parsed("POST", "/api/tasks/a%2Fb/ai"),
        Ok(Some(Route::AskTaskRead("a%2Fb".into())))
    );
    // A task named `ai` is still updated at its own address, and has no read at one segment.
    assert_eq!(
        parsed("POST", "/api/tasks/ai"),
        Ok(Some(Route::UpdateTask("ai".into())))
    );
    assert_eq!(parsed("GET", "/api/tasks/ai"), Ok(None));
    assert_eq!(parsed("GET", "/api/tasks/t1/ai/x"), Ok(None));
    // Other methods are no route.
    assert_eq!(parsed("PUT", "/api/tasks/t1/ai"), Ok(None));
}

#[test]
fn the_task_read_routes_are_resident_only() {
    for method in ["GET", "POST"] {
        let route = parsed(method, "/api/tasks/t1/ai").unwrap().unwrap();
        assert!(route.resident_only(), "{method}");
    }
}

#[test]
fn the_hand_over_route_comes_before_the_task_update_and_is_resident_only() {
    let route = parsed("POST", "/api/tasks/t1/hand").unwrap().unwrap();
    assert_eq!(route, Route::HandToWorker("t1".into()));
    assert!(route.resident_only());
    // The id is the segment as written, never decoded.
    assert_eq!(
        parsed("POST", "/api/tasks/a%2Fb/hand"),
        Ok(Some(Route::HandToWorker("a%2Fb".into())))
    );
    // A task named `hand` is still updated at its own address.
    assert_eq!(
        parsed("POST", "/api/tasks/hand"),
        Ok(Some(Route::UpdateTask("hand".into())))
    );
    assert_eq!(parsed("GET", "/api/tasks/t1/hand"), Ok(None));
}

#[test]
fn each_refusal_to_hand_the_drafts_over_has_its_status_and_why() {
    use super::super::handlers::hand_status;
    use crate::board::review::HandRefused as R;
    use crate::gate::Kind;
    for (why, status, because) in [
        (R::NoTask, 404, None),
        (R::Nothing, 400, None),
        (R::NoPr, 409, Some("no-pr")),
        (R::PrChanged, 409, Some("pr-changed")),
        (R::PrDone, 409, Some("pr-done")),
        (R::NoRecord, 409, Some("no-record")),
        (R::NoWorker, 409, Some("no-worker")),
        (R::NoGate, 409, Some("no-gate")),
        (R::GateWaiting(Kind::Plan), 409, Some("gate-waiting")),
        (R::GateChanged, 409, Some("gate-changed")),
        (R::Busy, 409, Some("busy")),
        (R::Unreadable("x".into()), 500, None),
        (R::Failed("x".into()), 500, None),
    ] {
        assert_eq!(hand_status(&why), (status, because), "{why:?}");
    }
}

#[test]
fn waking_the_hub_is_a_post_to_its_own_route() {
    assert!(matches!(
        parsed("POST", "/api/hub/wake"),
        Ok(Some(Route::WakeHub))
    ));
    // Not something a page may only look at.
    assert!(matches!(parsed("GET", "/api/hub/wake"), Ok(None)));
}

#[test]
fn reading_the_hub_s_title_is_a_post_that_a_hub_s_own_board_answers() {
    let route = parsed("POST", "/api/hub/title");
    assert!(matches!(route, Ok(Some(Route::ReadHubTitle))));
    assert!(matches!(parsed("GET", "/api/hub/title"), Ok(None)));
    // Like waking it: a board served alone is where it lives, not only the resident.
    assert!(!Route::<String>::ReadHubTitle.resident_only());
}

#[test]
fn a_task_created_from_the_page_is_checked_against_the_agents_registered_now() {
    let _sandbox = crate::testing::Sandbox::new(r#"{"repos": {}}"#);
    let dir = tempfile::tempdir().unwrap();
    let ctx = crate::registry::context_of(crate::kernel::identity::RepoInfo {
        main: dir.path().to_string_lossy().to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    })
    .unwrap();
    let server = crate::board::Server {
        ctx,
        token: String::new(),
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
    };
    let body = br#"{"title": "T", "status": "backlog", "agent": "mine"}"#;
    assert!(super::super::handlers::create_task(&server, body).is_err());
    // Registered after the server started.
    std::fs::write(
        crate::kernel::config::config_path(),
        r#"{"repos": {}, "agents": {"mine": {"runner": "mine {prompt}"}}}"#,
    )
    .unwrap();
    let made = super::super::handlers::create_task(&server, body).unwrap();
    assert_eq!(made["task"]["agent"], "mine");
}

#[test]
fn a_move_names_an_agent_and_asks_for_the_note_unless_told_not_to() {
    use super::super::handlers::{MoveAsked, move_request};
    use serde_json::json;
    for bad in [
        json!({}),
        json!({"agent": "  "}),
        json!({"agent": "codex", "save": "yes"}),
        json!({"agent": "codex", "stopped": 1}),
    ] {
        assert!(move_request(&bad).is_err(), "{bad}");
    }
    let asked = |save, stopped| {
        Ok(MoveAsked {
            agent: "codex".to_string(),
            save,
            stopped,
        })
    };
    assert_eq!(move_request(&json!({"agent": "codex"})), asked(true, false));
    assert_eq!(
        move_request(&json!({"agent": "codex", "save": false, "stopped": true})),
        asked(false, true)
    );
}
