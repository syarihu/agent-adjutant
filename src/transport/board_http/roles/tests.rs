use super::*;
use crate::testing::Sandbox;

fn server(dir: &std::path::Path) -> Server {
    Server {
        ctx: crate::registry::context_of(crate::kernel::identity::RepoInfo {
            main: dir.to_string_lossy().to_string(),
            nwo: "acme/widget".to_string(),
            repo: "widget".to_string(),
            hub: None,
            slug: "acme-widget".to_string(),
            hub_name: "adjutant-acme-widget".to_string(),
            nwo_source: "dirname",
        })
        .unwrap(),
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
    }
}

#[test]
fn a_choice_that_was_written_and_cannot_be_read_back_is_not_answered_as_a_failure() {
    let _sandbox = Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let answer = choose_with(
        &server(dir.path()),
        br#"{"role": "worker", "agent": "codex"}"#,
        |_| Err("the config went away".to_string()),
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(&answer).unwrap(),
        serde_json::json!({"saved": true, "unread": "the config went away"})
    );
    let written = crate::kernel::config::read_role_choices(
        &crate::kernel::config::role_choices_path(&crate::kernel::config::config_path()),
        "acme/widget",
    );
    assert_eq!(written.chosen.get(&RoleKey::Worker).unwrap(), "codex");
}

#[test]
fn a_choice_whose_file_cannot_be_read_back_is_not_shown_as_no_choice() {
    let _sandbox = Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let answer = choose_with(
        &server(dir.path()),
        br#"{"role": "worker", "agent": "codex"}"#,
        |nwo| {
            let mut view = roles(nwo)?;
            view.unreadable = Some("the choices cannot be read".to_string());
            Ok(view)
        },
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(&answer).unwrap(),
        serde_json::json!({"saved": true, "unread": "the choices cannot be read"})
    );
}
