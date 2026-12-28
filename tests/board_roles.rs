//! `/api/roles` and what the board state says of a choice that a start would refuse, on the
//! resident's boards and on a board served alone.

mod common;

use common::*;
use serde_json::{Value, json};

const CONFIG: &str = r#"{
  "notification": "true",
  "terminal": {"preset": "tmux", "session": "adjutant-test", "socket": "scratch"},
  "agents": {"reader": {"runner": "reader {prompt}", "selfReviewRunner": "reader --review"},
             "bare": {"runner": "bare {prompt}"}},
  "defaults": {"agentRunner": "mine {prompt}", "agentResumeRunner": "mine {sessionId}"},
  "repos": {"acme/widget": {"taskSource": "github", "issueRepo": "acme/widget", "reviewEngine": "codex"}}
}"#;

fn url(path: &str) -> String {
    format!("/b/{SLUG}{path}")
}

fn choices(fixture: &Fixture) -> std::path::PathBuf {
    fixture.config.with_file_name("config.roles.json")
}

fn roles_of(resident: &Resident) -> Value {
    let (status, body) = resident.get(&url("/api/roles"));
    assert_eq!(status, 200, "{body}");
    serde_json::from_str(&body).unwrap()
}

fn choose(resident: &Resident, body: Value) -> (u16, Value) {
    let (status, body) = resident.post(&url("/api/roles"), &body.to_string());
    (status, serde_json::from_str(&body).unwrap())
}

fn role<'a>(answer: &'a Value, name: &str) -> &'a Value {
    answer["roles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|role| role["role"] == name)
        .unwrap()
}

fn option<'a>(role: &'a Value, name: &str) -> &'a Value {
    role["options"]
        .as_array()
        .unwrap()
        .iter()
        .find(|option| option["name"] == name)
        .unwrap_or_else(|| panic!("no option {name}: {role}"))
}

#[test]
fn what_is_in_force_says_where_it_is_said() {
    let fixture = Fixture::new(CONFIG);
    let resident = Resident::start(&fixture);
    let answer = roles_of(&resident);

    assert_eq!(answer["repository"], "acme/widget");
    assert_eq!(answer["unreadable"], Value::Null);
    assert!(
        answer["path"]
            .as_str()
            .unwrap()
            .ends_with("config.roles.json")
    );

    let worker = role(&answer, "worker");
    assert_eq!(worker["board"], Value::Null);
    assert_eq!(worker["current"]["agent"], Value::Null);
    assert_eq!(worker["current"]["command"], "mine {prompt}");
    assert_eq!(worker["current"]["program"], "mine");
    assert_eq!(worker["current"]["source"], "defaults");
    assert_eq!(worker["current"]["olderKey"], "agentRunner");
    assert_eq!(worker["current"], worker["withoutBoard"]);

    let hub = role(&answer, "hub");
    assert_eq!(hub["current"]["agent"], "claude");
    assert_eq!(hub["current"]["source"], Value::Null);
    assert!(
        hub["current"]["command"]
            .as_str()
            .unwrap()
            .starts_with("claude")
    );
    assert_eq!(option(hub, "reader")["registered"], true);
    assert!(
        option(hub, "reader")["refusal"]
            .as_str()
            .unwrap()
            .contains("hubRunner")
    );

    let review = role(&answer, "selfReview");
    assert_eq!(review["current"]["agent"], "codex");
    assert_eq!(review["current"]["source"], "repository");
    assert_eq!(review["current"]["olderKey"], "reviewEngine");
    assert_eq!(review["current"]["command"], Value::Null);
    assert_eq!(option(review, "auto")["refusal"], Value::Null);
    assert_eq!(option(review, "agy")["refusal"], Value::Null);
    assert!(option(review, "bare")["refusal"].is_string());
}

#[test]
fn a_choice_is_saved_beside_the_config_and_cleared_again() {
    let fixture = Fixture::new(CONFIG);
    let resident = Resident::start(&fixture);

    let (status, answer) = choose(&resident, json!({"role": "worker", "agent": "codex"}));
    assert_eq!(status, 200, "{answer}");
    let worker = role(&answer, "worker");
    assert_eq!(worker["board"], "codex");
    assert_eq!(worker["current"]["agent"], "codex");
    assert_eq!(worker["current"]["source"], "board");
    assert_eq!(
        worker["current"]["setAside"],
        json!([
            {"key": "agentRunner", "level": "defaults"},
            {"key": "agentResumeRunner", "level": "defaults"}
        ])
    );
    assert_eq!(worker["withoutBoard"]["command"], "mine {prompt}");
    let written: Value =
        serde_json::from_str(&std::fs::read_to_string(choices(&fixture)).unwrap()).unwrap();
    assert_eq!(
        written,
        json!({"repos": {"acme/widget": {"worker": "codex"}}})
    );

    // A reviewer of its own command shows that command.
    let (status, answer) = choose(&resident, json!({"role": "selfReview", "agent": "reader"}));
    assert_eq!(status, 200, "{answer}");
    let review = role(&answer, "selfReview");
    assert_eq!(review["current"]["command"], "reader --review");
    assert_eq!(
        review["current"]["setAside"],
        json!([{"key": "reviewEngine", "level": "repository"}])
    );

    for (role_name, clear) in [("worker", Value::Null), ("selfReview", json!("  "))] {
        let (status, answer) = choose(&resident, json!({"role": role_name, "agent": clear}));
        assert_eq!(status, 200, "{answer}");
        assert_eq!(role(&answer, role_name)["board"], Value::Null);
    }
    assert_eq!(
        role(&roles_of(&resident), "worker")["current"]["source"],
        "defaults"
    );
}

const AGY_REVIEW: &str = r#"agy --mode auto --disable-slash-commands --settings '{"permissions":{"deny":["write_file(*)","command(*)","mcp(*)"]}}' --model {model}"#;

#[test]
fn agys_review_command_is_shown() {
    let fixture =
        Fixture::new(&CONFIG.replace(r#""reviewEngine": "codex""#, r#""reviewEngine": "agy""#));
    let resident = Resident::start(&fixture);
    let answer = roles_of(&resident);
    let review = role(&answer, "selfReview");
    assert_eq!(review["current"]["agent"], "agy");
    assert_eq!(review["current"]["command"], AGY_REVIEW);

    let (status, answer) = choose(&resident, json!({"role": "selfReview", "agent": "agy"}));
    assert_eq!(status, 200, "{answer}");
    assert_eq!(
        role(&answer, "selfReview")["current"]["command"],
        AGY_REVIEW
    );
}

#[test]
fn a_refused_choice_is_a_400_and_writes_nothing() {
    let fixture = Fixture::new(CONFIG);
    let resident = Resident::start(&fixture);
    for body in [
        json!({"role": "worker", "agent": "nope"}),
        json!({"role": "hub", "agent": "reader"}),
        json!({"role": "selfReview", "agent": "bare"}),
        json!({"role": "reviewer", "agent": "codex"}),
        json!({"role": "worker"}),
        json!({"role": "worker", "agent": 1}),
    ] {
        let (status, answer) = choose(&resident, body.clone());
        assert_eq!(status, 400, "{body}: {answer}");
        assert!(answer["error"].is_string(), "{answer}");
    }
    assert!(!choices(&fixture).exists());
}

#[test]
fn a_repository_with_several_hubs_has_one_choice() {
    let fixture = Fixture::new(CONFIG);
    listed_parent_hub(&fixture);
    let resident = Resident::start(&fixture);
    let (status, answer) = choose(&resident, json!({"role": "hub", "agent": "codex"}));
    assert_eq!(status, 200, "{answer}");
    let (status, body) = resident.get(&format!("/b/{FEATURE_SLUG}/api/roles"));
    assert_eq!(status, 200, "{body}");
    let parent: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(parent["repository"], "acme/widget");
    assert_eq!(role(&parent, "hub")["board"], "codex");
}

#[test]
fn a_file_that_cannot_be_read_is_said_left_alone_and_refuses_the_starts() {
    let fixture = Fixture::new(CONFIG);
    std::fs::write(choices(&fixture), "{oops").unwrap();
    let resident = Resident::start(&fixture);

    let answer = roles_of(&resident);
    assert!(
        answer["unreadable"]
            .as_str()
            .unwrap()
            .contains("config.roles.json")
    );
    assert_eq!(role(&answer, "worker")["board"], Value::Null);

    let (status, refused) = choose(&resident, json!({"role": "worker", "agent": "codex"}));
    assert_eq!(status, 400, "{refused}");
    assert_eq!(std::fs::read_to_string(choices(&fixture)).unwrap(), "{oops");

    let state = state_of(&resident);
    for key in ["hubStart", "sessionStart"] {
        assert!(
            state[key]["refusal"]
                .as_str()
                .unwrap()
                .contains("config.roles.json"),
            "{state}"
        );
    }
}

#[test]
fn a_chosen_agent_that_is_gone_is_listed_and_refused_where_a_start_is_offered() {
    let fixture = Fixture::new(CONFIG);
    std::fs::write(
        choices(&fixture),
        r#"{"repos": {"acme/widget": {"worker": "gone", "hub": "gone"}}}"#,
    )
    .unwrap();
    let resident = Resident::start(&fixture);

    let answer = roles_of(&resident);
    let worker = role(&answer, "worker");
    assert_eq!(option(worker, "gone")["registered"], false);
    assert!(
        worker["current"]["refusal"]
            .as_str()
            .unwrap()
            .contains("gone")
    );
    assert_eq!(worker["current"]["command"], Value::Null);

    let state = state_of(&resident);
    assert!(
        state["sessionStart"]["refusal"]
            .as_str()
            .unwrap()
            .contains("gone")
    );
    assert!(
        state["hubStart"]["refusal"]
            .as_str()
            .unwrap()
            .contains("gone")
    );
    assert_eq!(state["hubStart"]["available"], true);
    // No saved conversation, so no hub's start would get round it.
    assert!(state["hubStart"].get("resumes").is_none());
}

#[test]
fn nothing_chosen_leaves_the_state_as_it_was() {
    let fixture = Fixture::new(QUIET);
    let resident = Resident::start(&fixture);
    let state = state_of(&resident);
    assert_eq!(state["hubStart"], json!({"available": false}));
    assert_eq!(state["sessionStart"], json!({"agent": "claude"}));
}

#[test]
fn a_board_served_alone_answers_the_same_routes() {
    let fixture = Fixture::new(CONFIG);
    let mut board = Reaped(
        fixture
            .command(["serve", "--port", "0", "--no-open"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut said = String::new();
    std::io::BufReader::new(board.stdout.as_mut().unwrap())
        .read_line(&mut said)
        .unwrap();
    let url = said.split(" — ").nth(1).unwrap().trim().to_string();
    let (host, query) = url
        .strip_prefix("http://")
        .unwrap()
        .split_once('/')
        .unwrap();
    let port: u16 = host.rsplit(':').next().unwrap().parse().unwrap();
    let token = query.split("token=").nth(1).unwrap();

    let (status, body) = post(
        port,
        token,
        "/api/roles",
        r#"{"role": "hub", "agent": "codex"}"#,
    );
    let (got, read) = get(port, token, "/api/roles");
    board.kill().unwrap();
    board.wait().unwrap();

    assert_eq!(status, 200, "{body}");
    assert_eq!(got, 200, "{read}");
    let read: Value = serde_json::from_str(&read).unwrap();
    assert_eq!(role(&read, "hub")["board"], "codex");
}

#[test]
fn a_hub_that_would_reopen_its_conversation_is_named_beside_the_refusal() {
    let fixture = Fixture::new(CONFIG);
    // An unreadable file refuses a fresh start and says nothing against a resume.
    std::fs::write(choices(&fixture), "{oops").unwrap();
    let sessions = fixture.state.join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(
        sessions.join(format!("{SLUG}.json")),
        json!({"sessionId": "sid-1", "nwo": "acme/widget", "hubName": HUB,
               "agent": "claude"})
        .to_string(),
    )
    .unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    std::fs::write(
        sessions.join(format!("{SLUG}.alive")),
        json!({"sessionId": "sid-1", "lastAlive": now}).to_string(),
    )
    .unwrap();
    let resident = Resident::start(&fixture);
    let state = state_of(&resident);
    assert!(state["hubStart"]["refusal"].is_string(), "{state}");
    assert_eq!(state["hubStart"]["resumes"], json!(["hub"]), "{state}");
}

#[test]
fn a_name_in_roles_says_which_level_of_the_config_it_is_from() {
    let fixture = Fixture::new(
        r#"{
          "roles": {"hub": "codex"},
          "defaults": {"roles": {"worker": "agy"}},
          "repos": {"acme/widget": {"taskSource": "github", "issueRepo": "acme/widget",
                                    "roles": {"selfReview": "claude"}}}
        }"#,
    );
    let resident = Resident::start(&fixture);
    let answer = roles_of(&resident);
    for (name, agent, source) in [
        ("hub", "codex", "topLevel"),
        ("worker", "agy", "defaults"),
        ("selfReview", "claude", "repository"),
    ] {
        let now = &role(&answer, name)["current"];
        assert_eq!(now["agent"], agent, "{now}");
        assert_eq!(now["source"], source, "{now}");
        assert_eq!(now["olderKey"], Value::Null, "{now}");
    }
}

#[test]
fn a_session_that_says_no_program_is_not_shown_as_the_agent_chosen_since() {
    let fixture = Fixture::new(
        r#"{"notification": "true",
            "terminal": {"preset": "tmux", "session": "adjutant-test", "socket": "scratch"},
            "repos": {"acme/widget": {"taskSource": "github", "issueRepo": "acme/widget"}}}"#,
    );
    let dir = fixture.repo.join(".claude");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("adjutant-worker.json"),
        json!({"pid": std::process::id(), "title": "t"}).to_string(),
    )
    .unwrap();
    let resident = Resident::start(&fixture);
    let (status, _) = choose(&resident, json!({"role": "worker", "agent": "codex"}));
    assert_eq!(status, 200);
    let (_, body) = resident.get(&url("/api/state"));
    let state: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(state["sessionStart"]["agent"], "codex");
    let session = state["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|session| session["id"] == "worker-main")
        .unwrap_or_else(|| panic!("{state}"));
    assert_eq!(session["agent"], "claude");
}

/// A hub started by name is restarted by the registry even where `hubRunner` is your own and
/// `hubResumeRunner` is not set, which is what the board-wide answer goes by.
#[test]
fn a_hub_says_for_itself_whether_its_saved_conversation_can_be_restarted() {
    let fixture = Fixture::new(
        r#"{"notification": "true",
            "terminal": {"preset": "tmux", "session": "adjutant-test", "socket": "scratch"},
            "defaults": {"hubRunner": "mine -n {name} --session-id {sessionId} {prompt}"},
            "roles": {"hub": "claude"},
            "repos": {"acme/widget": {}}}"#,
    );
    let sessions = fixture.state.join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    let save = |saved: Value| {
        std::fs::write(sessions.join(format!("{SLUG}.json")), saved.to_string()).unwrap();
    };
    save(
        json!({"sessionId": "sid-1", "nwo": "acme/widget", "hubName": HUB,
                "agent": "claude", "agentName": "claude"}),
    );
    let resident = Resident::start(&fixture);
    let hub = |state: &Value| {
        state["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|session| session["id"] == "hub")
            .unwrap()
            .clone()
    };
    let state = state_of(&resident);
    assert_eq!(state["hubResume"]["available"], false, "{state}");
    assert_eq!(hub(&state)["hubResume"]["available"], true, "{state}");

    // Started from the runner keys: the same answer as the board's.
    save(json!({"sessionId": "sid-1", "nwo": "acme/widget", "hubName": HUB}));
    let state = state_of(&resident);
    assert!(hub(&state).get("hubResume").is_none(), "{state}");
}
