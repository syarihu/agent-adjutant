use super::*;
use crate::kernel::identity::RepoInfo;
use crate::testing::Sandbox;

fn ctx() -> Context {
    context_of(RepoInfo {
        main: "/tmp/acme-widget".to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    })
    .unwrap()
}

fn written() -> Value {
    let text = std::fs::read_to_string(role_choices_path(&config_path())).unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn a_choice_is_written_read_back_and_cleared() {
    let _sandbox = Sandbox::empty();
    choose_role(&ctx(), RoleKey::Worker, Some("codex")).unwrap();
    choose_role(&ctx(), RoleKey::Hub, Some(" agy ")).unwrap();
    assert_eq!(
        written(),
        json!({"repos": {"acme/widget": {"worker": "codex", "hub": "agy"}}})
    );
    let roles = ctx().settings.roles;
    assert_eq!(roles.worker.unwrap().name, "codex");
    assert_eq!(roles.hub.unwrap().name, "agy");

    choose_role(&ctx(), RoleKey::Worker, None).unwrap();
    choose_role(&ctx(), RoleKey::Hub, Some("  ")).unwrap();
    assert_eq!(written(), json!({"repos": {}}));
    assert!(ctx().settings.roles.is_empty());
}

#[test]
fn what_this_version_does_not_know_is_kept_and_the_entry_is_not_doubled() {
    let _sandbox = Sandbox::empty();
    std::fs::write(
        role_choices_path(&config_path()),
        r#"{"version": 2, "repos": {"Acme/Widget": {"later": true}, "acme/other": {"hub": "agy"}}}"#,
    )
    .unwrap();
    choose_role(&ctx(), RoleKey::Worker, Some("codex")).unwrap();
    assert_eq!(
        written(),
        json!({"version": 2, "repos": {
            "Acme/Widget": {"later": true, "worker": "codex"},
            "acme/other": {"hub": "agy"}
        }})
    );
}

#[test]
fn a_name_a_start_would_refuse_is_not_written() {
    let _sandbox =
        Sandbox::new(r#"{"repos": {}, "agents": {"bare": {"runner": "bare {prompt}"}}}"#);
    for (role, name) in [
        (RoleKey::Worker, "nope"),
        (RoleKey::Hub, "bare"),
        (RoleKey::SelfReview, "codex2"),
        (RoleKey::SelfReview, "bare"),
    ] {
        let why = choose_role(&ctx(), role, Some(name)).unwrap_err();
        assert!(why.contains(name), "{why}");
    }
    assert!(!role_choices_path(&config_path()).exists());
}

#[test]
fn a_file_that_cannot_be_read_is_never_rewritten() {
    let _sandbox = Sandbox::empty();
    let path = role_choices_path(&config_path());
    // The last is an entry the reader refuses for another role than the one written.
    for text in [
        "not json",
        r#"{"repos": {"acme/widget": 1}}"#,
        r#"{"repos": {"Acme/Widget": {"hub": 7}}}"#,
    ] {
        std::fs::write(&path, text).unwrap();
        for agent in [Some("codex"), None] {
            let why = choose_role(&ctx(), RoleKey::Worker, agent).unwrap_err();
            assert!(why.contains("config.roles.json"), "{why}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
    }
}
