//! `roles`: which level's choice stands for each role, and what the board's file says.

use super::super::*;
use crate::kernel::agents::{
    AGY_REVIEW_RUNNER, CLAUDE_REVIEW_RUNNER, Role, default_command, registry_on, role_agent,
    role_refusal,
};
use serde_json::{Value, json};
use std::path::Path;

fn resolve_with(raw: &Value, choices: RoleChoices) -> (Settings, Vec<String>) {
    let env = ResolveEnv {
        role_choices: choices,
        ..ResolveEnv::default()
    };
    let (_, _, settings, warnings) = resolve_from_value(raw, "acme/widget", &env);
    (settings, warnings)
}

fn resolve(raw: Value) -> (Settings, Vec<String>) {
    resolve_with(&raw, RoleChoices::default())
}

fn board(chosen: &[(RoleKey, &str)]) -> RoleChoices {
    RoleChoices {
        path: "/cfg/config.roles.json".to_string(),
        chosen: chosen
            .iter()
            .map(|(role, name)| (*role, name.to_string()))
            .collect(),
        unreadable: None,
    }
}

fn older(key: &'static str, level: RoleSource) -> OlderKey {
    OlderKey { key, level }
}

/// The name and source chosen for `role`.
fn chosen(settings: &Settings, role: RoleKey) -> Option<(&str, RoleSource)> {
    settings
        .roles
        .get(role)
        .map(|choice| (choice.name.as_str(), choice.source))
}

fn registered(entry: Value, defaults: Value, root_roles: Value) -> Value {
    let mut entry = entry;
    entry["taskSource"] = json!("github");
    entry["issueRepo"] = json!("acme/widget");
    json!({"repos": {"acme/widget": entry}, "defaults": defaults, "roles": root_roles})
}

#[test]
fn without_roles_nothing_is_chosen_and_nothing_is_printed() {
    let (settings, _) = resolve(registered(json!({}), json!({}), Value::Null));
    assert!(settings.roles.is_empty());
    let printed = serde_json::to_value(&settings).unwrap();
    assert!(printed.get("roles").is_none());
    assert_eq!(role_agent(&settings, Role::Worker), "claude");
}

#[test]
fn the_most_specific_level_wins_for_every_role() {
    let all = |name: &str| json!({"hub": name, "worker": name, "selfReview": name});
    let raw = registered(
        json!({"roles": all("codex")}),
        json!({"roles": all("agy")}),
        all("claude"),
    );
    let (settings, _) = resolve(raw.clone());
    let under_board = resolve_with(
        &raw,
        board(&[
            (RoleKey::Hub, "agy"),
            (RoleKey::Worker, "claude"),
            (RoleKey::SelfReview, "auto"),
        ]),
    )
    .0;
    for role in RoleKey::ALL {
        assert_eq!(
            chosen(&settings, role),
            Some(("codex", RoleSource::Repository))
        );
        assert_eq!(chosen(&under_board, role).unwrap().1, RoleSource::Board);
    }
    let (settings, _) = resolve(registered(
        json!({}),
        json!({"roles": all("agy")}),
        all("claude"),
    ));
    assert_eq!(
        chosen(&settings, RoleKey::Hub),
        Some(("agy", RoleSource::Defaults))
    );
    let (settings, _) = resolve(registered(json!({}), json!({}), all("claude")));
    for role in RoleKey::ALL {
        assert_eq!(
            chosen(&settings, role),
            Some(("claude", RoleSource::TopLevel))
        );
    }
}

#[test]
fn an_older_key_beats_a_name_below_it_and_loses_to_one_beside_it() {
    let below = json!({"roles": {"worker": "codex", "hub": "codex", "selfReview": "codex"}});
    let (settings, _) = resolve(registered(
        json!({"agentRunner": "mine {prompt}", "hubRunner": "mine {prompt}", "reviewEngine": "claude"}),
        below.clone(),
        Value::Null,
    ));
    assert!(settings.roles.is_empty());
    assert!(!registry_on(&settings, Role::Worker));

    let (settings, _) = resolve(registered(
        json!({"agentRunner": "mine {prompt}", "agentResumeRunner": "mine {sessionId}",
               "reviewEngine": "claude", "roles": {"worker": "codex", "selfReview": "codex"}}),
        json!({}),
        Value::Null,
    ));
    assert!(registry_on(&settings, Role::Worker));
    assert_eq!(default_command(&settings, Role::Worker).program(), "codex");
    assert_eq!(
        settings.roles.worker.as_ref().unwrap().set_aside,
        vec![
            older("agentRunner", RoleSource::Repository),
            older("agentResumeRunner", RoleSource::Repository)
        ]
    );
    assert_eq!(
        settings.roles.self_review.as_ref().unwrap().set_aside,
        vec![older("reviewEngine", RoleSource::Repository)]
    );
}

#[test]
fn only_a_start_command_in_effect_stands_in_the_way_of_a_name() {
    let below = json!({"roles": {"worker": "codex"}});
    for entry in [
        json!({"agentResumeRunner": "mine {sessionId}"}),
        json!({"agentRunner": null}),
        json!({"agentRunner": "  "}),
    ] {
        let (settings, _) = resolve(registered(entry.clone(), below.clone(), Value::Null));
        assert_eq!(
            chosen(&settings, RoleKey::Worker),
            Some(("codex", RoleSource::Defaults)),
            "{entry}"
        );
    }
    // A command the repository unset is not the one in effect.
    let (settings, _) = resolve(registered(
        json!({"agentRunner": null}),
        json!({"agentRunner": "mine {prompt}"}),
        json!({"worker": "codex"}),
    ));
    assert_eq!(
        chosen(&settings, RoleKey::Worker),
        Some(("codex", RoleSource::TopLevel))
    );
}

#[test]
fn a_written_review_engine_counts_only_where_it_is_read() {
    let root = json!({"selfReview": "codex"});
    let (settings, _) = resolve(registered(
        json!({"reviewEngine": null}),
        json!({}),
        root.clone(),
    ));
    assert_eq!(chosen(&settings, RoleKey::SelfReview), None);
    // An unregistered repository does not read `reviewEngine`, so it says nothing there.
    let (settings, _) = resolve(json!({"defaults": {"reviewEngine": "claude"}, "roles": root}));
    assert_eq!(
        chosen(&settings, RoleKey::SelfReview),
        Some(("codex", RoleSource::TopLevel))
    );
}

#[test]
fn null_inherits_nothing_and_blank_says_nothing() {
    let below = json!({"roles": {"worker": "codex", "hub": "codex"}});
    let (settings, _) = resolve(registered(
        json!({"roles": {"worker": null, "hub": " "}}),
        below.clone(),
        Value::Null,
    ));
    assert_eq!(chosen(&settings, RoleKey::Worker), None);
    assert_eq!(
        chosen(&settings, RoleKey::Hub),
        Some(("codex", RoleSource::Defaults))
    );
    let (settings, _) = resolve(registered(json!({"roles": null}), below, Value::Null));
    assert!(settings.roles.is_empty());
}

#[test]
fn a_value_that_cannot_name_an_agent_is_refused_and_never_passed_over() {
    for (entry, reason) in [
        (json!({"roles": "codex"}), "has to be an object"),
        (
            json!({"roles": {"worker": 3}}),
            "has to be the name of an agent",
        ),
        (
            json!({"roles": {"worker": ["codex"]}}),
            "has to be the name of an agent",
        ),
    ] {
        let (settings, warnings) = resolve(registered(
            entry.clone(),
            json!({"roles": {"worker": "codex"}}),
            Value::Null,
        ));
        let refusal = role_refusal(&settings, RoleKey::Worker).unwrap_err();
        assert!(refusal.contains(reason), "{entry}: {refusal}");
        assert!(warnings.contains(&refusal), "{entry}: {warnings:?}");
        assert_ne!(default_command(&settings, Role::Worker).program(), "claude");
    }
}

#[test]
fn a_wrong_shape_is_warned_about_once_for_each_level_that_holds_it() {
    let (_, warnings) = resolve(registered(
        json!({"roles": {"worker": "codex", "hub": "codex", "selfReview": "codex"}}),
        json!({"roles": "codex"}),
        json!({"worker": 3}),
    ));
    let said: Vec<&String> = warnings.iter().filter(|w| w.contains("roles")).collect();
    assert_eq!(
        said,
        [
            "roles.worker is a number but has to be the name of an agent",
            "defaults: roles is a string but has to be an object",
        ]
    );
    let (_, warnings) = resolve(json!({"defaults": {"roles": "codex"}}));
    let said = warnings.iter().filter(|w| w.contains("roles")).count();
    assert_eq!(said, 1, "{warnings:?}");
}

#[test]
fn an_unknown_name_is_warned_about_refused_and_shown_as_chosen() {
    let (settings, warnings) = resolve(json!({"defaults": {"roles": {
        "worker": "nope", "hub": "nope", "selfReview": "nope", "reviewer": "claude", "//": "why"
    }}}));
    for role in RoleKey::ALL {
        let refusal = role_refusal(&settings, role).unwrap_err();
        assert!(refusal.contains("nope"), "{refusal}");
        assert!(warnings.contains(&refusal), "{warnings:?}");
    }
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("roles.reviewer is not a role")),
        "{warnings:?}"
    );
    assert!(
        !warnings.iter().any(|w| w.contains("roles.//")),
        "{warnings:?}"
    );
    for role in [Role::Worker, Role::Hub] {
        assert_eq!(default_command(&settings, role).program(), "nope");
        assert_eq!(
            crate::kernel::agents::configured_runner(&settings, role).as_deref(),
            Some("nope")
        );
    }
}

#[test]
fn what_each_agent_can_do_decides_what_it_is_refused_for() {
    let agents = json!({
        "bare": {"runner": "bare {prompt}"},
        "reader": {"runner": "reader {prompt}", "selfReviewRunner": "reader --read-only"}
    });
    let refused = |role: RoleKey, name: &str| {
        let (settings, _) = resolve(json!({"defaults": {
            "agents": agents, "roles": {(role.as_str()): name}
        }}));
        role_refusal(&settings, role).err()
    };
    assert!(
        refused(RoleKey::Hub, "bare")
            .unwrap()
            .contains("no hubRunner")
    );
    assert_eq!(refused(RoleKey::Worker, "bare"), None);
    for name in ["auto", "claude", "codex", "agy", "reader"] {
        assert_eq!(refused(RoleKey::SelfReview, name), None, "{name}");
    }
    let why = refused(RoleKey::SelfReview, "bare").unwrap();
    assert!(why.contains("no selfReviewRunner"), "{why}");
}

#[test]
fn claude_and_agy_have_a_review_command_built_in_and_one_of_ones_own_replaces_it() {
    let (settings, _) = resolve(json!({}));
    let command =
        |settings: &Settings, name: &str| settings.agents[name].self_review_runner.clone();
    assert_eq!(
        command(&settings, "claude").as_deref(),
        Some(CLAUDE_REVIEW_RUNNER)
    );
    assert_eq!(command(&settings, "codex"), None);
    assert_eq!(
        command(&settings, "agy").as_deref(),
        Some(AGY_REVIEW_RUNNER)
    );

    let (settings, warnings) = resolve(json!({
        "agents": {"claude": {"selfReviewRunner": "cr -p --model {model}"},
                   "codex": {"selfReviewRunner": "cx {prompt}"}},
        "defaults": {"agents": {"agy": {"selfReviewRunner": "agr"}}}
    }));
    assert_eq!(
        command(&settings, "claude").as_deref(),
        Some("cr -p --model {model}")
    );
    assert_eq!(command(&settings, "agy").as_deref(), Some("agr"));
    assert_eq!(command(&settings, "codex"), None);
    assert!(
        warnings
            .iter()
            .any(|w| w.starts_with("agents.codex.selfReviewRunner is ignored: {prompt}")),
        "{warnings:?}"
    );
}

#[test]
fn the_boards_file_stands_beside_the_config_under_its_name() {
    for (config, choices) in [
        ("/cfg/config.json", "/cfg/config.roles.json"),
        ("/cfg/adj.work.json", "/cfg/adj.work.roles.json"),
        ("/cfg/settings", "/cfg/settings.roles.json"),
    ] {
        assert_eq!(role_choices_path(Path::new(config)), Path::new(choices));
    }
}

#[test]
fn the_boards_file_is_read_for_one_repository_in_any_case() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.roles.json");
    assert_eq!(
        read_role_choices(&path, "acme/widget").chosen,
        Default::default()
    );
    assert_eq!(read_role_choices(&path, "acme/widget").unreadable, None);
    std::fs::write(
        &path,
        r#"{"repos": {"Acme/Widget": {"worker": "codex", "hub": null, "later": 1},
                      "acme/other": {"worker": 7}}, "version": 2}"#,
    )
    .unwrap();
    let read = read_role_choices(&path, "acme/widget");
    assert_eq!(read.chosen, board(&[(RoleKey::Worker, "codex")]).chosen);
    assert_eq!(read.unreadable, None);
}

#[test]
fn a_file_that_is_there_and_cannot_be_used_is_not_read_as_no_choice() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.roles.json");
    for text in [
        "not json",
        "[]",
        r#"{"repos": []}"#,
        r#"{"repos": {"acme/widget": "codex"}}"#,
        r#"{"repos": {"acme/widget": {"worker": 7}}}"#,
    ] {
        std::fs::write(&path, text).unwrap();
        assert!(
            read_role_choices(&path, "acme/widget").unreadable.is_some(),
            "{text}"
        );
    }
    #[cfg(unix)]
    {
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(dir.path().join("gone"), &path).unwrap();
        assert!(read_role_choices(&path, "acme/widget").unreadable.is_some());
    }
}

#[test]
fn an_unreadable_file_refuses_every_fresh_start_and_is_warned_about() {
    let unreadable = RoleChoices {
        path: "/cfg/config.roles.json".to_string(),
        unreadable: Some("not valid JSON".to_string()),
        ..RoleChoices::default()
    };
    let (settings, warnings) = resolve_with(
        &json!({"defaults": {"agentRunner": "mine {prompt}"}}),
        unreadable,
    );
    for role in RoleKey::ALL {
        let refusal = role_refusal(&settings, role).unwrap_err();
        assert!(refusal.contains("/cfg/config.roles.json"), "{refusal}");
    }
    assert!(
        warnings.iter().any(|w| w.contains("config.roles.json")),
        "{warnings:?}"
    );
    // What would be started is still shown as the config says.
    assert_eq!(default_command(&settings, Role::Worker).program(), "mine");
}

#[test]
fn a_machine_with_no_config_file_has_the_boards_choices() {
    let sandbox = crate::testing::Sandbox::empty();
    let config = config_path();
    std::fs::remove_file(&config).unwrap();
    std::fs::write(
        role_choices_path(&config),
        r#"{"repos": {"acme/widget": {"worker": "codex"}}}"#,
    )
    .unwrap();
    let resolved = resolve_config("acme/widget").unwrap();
    assert!(!resolved.registered);
    assert_eq!(role_agent(&resolved.settings, Role::Worker), "codex");
    assert_eq!(resolved.warnings.len(), 1, "{:?}", resolved.warnings);
    drop(sandbox);
}

#[test]
fn the_older_key_in_effect_is_known_with_its_level() {
    let (settings, _) = resolve(registered(
        json!({"reviewEngine": "codex", "roles": {"worker": null}}),
        json!({"agentRunner": "mine {prompt}"}),
        Value::Null,
    ));
    assert!(settings.roles.is_empty());
    assert_eq!(
        settings.roles.older.get(&RoleKey::Worker),
        Some(&older("agentRunner", RoleSource::Defaults))
    );
    assert_eq!(
        settings.roles.older.get(&RoleKey::SelfReview),
        Some(&older("reviewEngine", RoleSource::Repository))
    );
    assert_eq!(settings.roles.older.get(&RoleKey::Hub), None);

    let (settings, _) = resolve_with(
        &registered(
            json!({}),
            json!({"agentRunner": "mine {prompt}"}),
            Value::Null,
        ),
        board(&[(RoleKey::Worker, "codex")]),
    );
    assert_eq!(
        settings.roles.worker.unwrap().set_aside,
        vec![older("agentRunner", RoleSource::Defaults)]
    );
}
