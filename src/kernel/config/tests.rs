use super::*;

mod roles;

#[test]
fn a_relative_value_is_anchored_to_the_directory_it_was_given_in() {
    let cwd = Path::new("/work/repo");
    assert_eq!(
        anchored("my-config.json", cwd),
        Some(PathBuf::from("/work/repo/my-config.json"))
    );
    assert_eq!(
        anchored("./sub/config.json", cwd),
        Some(PathBuf::from("/work/repo/sub/config.json"))
    );
    let up = anchored("../config.json", cwd).unwrap();
    assert!(up.is_absolute());
    assert_eq!(up, PathBuf::from("/work/repo/../config.json"));
}

#[test]
fn an_absolute_empty_or_home_relative_value_is_left_as_it_was() {
    let cwd = Path::new("/work/repo");
    assert_eq!(anchored("/etc/adjutant/config.json", cwd), None);
    assert_eq!(anchored("", cwd), None);
    assert_eq!(anchored("~", cwd), None);
    assert_eq!(anchored("~/cfg/config.json", cwd), None);
}

/// Nothing from the environment, always and explicitly: no startup flag, no tmux session or
/// socket. Those a hub exports are `resolve_config`'s to read, and a test that picked them
/// up from the terminal would be reporting on the tab it was run in.
fn resolve(raw: Value, nwo: &str) -> (Option<Value>, Settings, Vec<String>) {
    let (_, config, settings, warnings) = resolve_from_value(&raw, nwo, &ResolveEnv::default());
    (config, settings, warnings)
}

#[test]
fn an_unregistered_repo_still_gets_settings() {
    let (config, settings, _) = resolve(
        json!({"terminal": {"spawn": "tmux new-window {command}"}, "repos": {}}),
        "acme/widget",
    );
    assert!(config.is_none());
    assert_eq!(
        settings.terminal.spawn.as_deref(),
        Some("tmux new-window {command}")
    );
}

#[test]
fn the_flat_shorthand_becomes_one_source() {
    let (config, _, _) = resolve(
        json!({"repos": {"acme/web": {
            "taskSource": "github",
            "issueRepo": "acme/web",
            "issueKeys": {"acme/web": "WEB"},
            "ide": "code"
        }}}),
        "acme/web",
    );
    let config = config.unwrap();
    let sources = config["taskSources"].as_array().unwrap();
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0]["type"], "github");
    assert_eq!(sources[0]["issueRepo"], "acme/web");
    // The source keys are lifted, not copied: two places to read `issueRepo` from is how
    // a prompt ends up reading the stale one.
    assert!(config.get("issueRepo").is_none());
    assert!(config.get("taskSource").is_none());
}

#[test]
fn every_source_gets_a_worktree_name_so_two_trackers_cannot_collide() {
    let (config, _, _) = resolve(
        json!({"repos": {"acme/app": {"taskSources": [
            {"type": "github-project", "projectOwner": "acme", "projectNumber": 9}
        ], "issueKeys": {"acme/app": "WID"}, "ide": "studio"}}}),
        "acme/app",
    );
    assert_eq!(
        config.unwrap()["taskSources"][0]["worktreeName"],
        DEFAULT_WORKTREE_NAME
    );
}

#[test]
fn defaults_merge_under_the_entry_but_never_supply_sources() {
    let (config, _, warnings) = resolve(
        json!({
            "defaults": {"selfReviewRounds": 3, "draftPr": true, "taskSource": "github"},
            "repos": {"acme/app": {
                "selfReviewRounds": 9,
                "taskSources": [{"type": "github", "issueRepo": "acme/app"}],
                "issueKeys": {"acme/app": "WID"},
                "ide": "code"
            }}
        }),
        "acme/app",
    );
    let config = config.unwrap();
    assert_eq!(config["selfReviewRounds"], 9);
    assert_eq!(config["draftPr"], true);
    assert_eq!(config["taskSources"].as_array().unwrap().len(), 1);
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("taskSource in defaults"))
    );
}

#[test]
fn builtin_defaults_fill_the_gaps() {
    let (config, _, _) = resolve(
        json!({"repos": {"acme/app": {"taskSource": "github", "issueRepo": "acme/app",
               "issueKeys": {"acme/app": "WID"}, "ide": "code"}}}),
        "acme/app",
    );
    let config = config.unwrap();
    assert_eq!(config["reviewEffort"], "high");
    assert_eq!(config["selfReviewRounds"], 5);
    assert_eq!(config["baseBranch"], "auto");
    assert_eq!(config["copilotReview"], "ask");
}

#[test]
fn copilot_review_is_set_per_repo_over_defaults() {
    let (config, _, warnings) = resolve(
        json!({
            "defaults": {"copilotReview": "never"},
            "repos": {
                "acme/app": {"taskSource": "github", "issueRepo": "acme/app",
                    "issueKeys": {"acme/app": "WID"}, "ide": "code",
                    "copilotReview": "always"},
                "acme/lib": {"taskSource": "github", "issueRepo": "acme/lib",
                    "issueKeys": {"acme/lib": "XYZ"}, "ide": "code"}
            }
        }),
        "acme/app",
    );
    assert_eq!(config.unwrap()["copilotReview"], "always");
    assert!(!warnings.iter().any(|w| w.contains("copilotReview")));

    let (config, _, _) = resolve(
        json!({
            "defaults": {"copilotReview": "never"},
            "repos": {"acme/lib": {"taskSource": "github", "issueRepo": "acme/lib",
                "issueKeys": {"acme/lib": "XYZ"}, "ide": "code"}}
        }),
        "acme/lib",
    );
    assert_eq!(config.unwrap()["copilotReview"], "never");
}

#[test]
fn merge_defaults_to_person_and_is_set_per_repo() {
    let (config, _, _) = resolve(
        json!({"repos": {"acme/app": {"taskSource": "github", "issueRepo": "acme/app",
               "issueKeys": {"acme/app": "WID"}, "ide": "code"}}}),
        "acme/app",
    );
    assert_eq!(config.unwrap()["merge"], "person");

    let (config, _, warnings) = resolve(
        json!({
            "defaults": {"merge": "person"},
            "repos": {"acme/app": {"taskSource": "github", "issueRepo": "acme/app",
                "issueKeys": {"acme/app": "WID"}, "ide": "code", "merge": "hub"}}
        }),
        "acme/app",
    );
    assert_eq!(config.unwrap()["merge"], "hub");
    assert!(!warnings.iter().any(|w| w.contains("merge ")));
}

#[test]
fn an_unknown_merge_value_is_reported() {
    for value in [json!("hubb"), json!(true)] {
        let (_, _, warnings) = resolve(
            json!({"repos": {"acme/app": {"taskSource": "github", "issueRepo": "acme/app",
                   "issueKeys": {"acme/app": "WID"}, "ide": "code",
                   "merge": value}}}),
            "acme/app",
        );
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("merge") && w.contains("treated as person")),
            "no warning for {value}: {warnings:?}"
        );
    }
}

/// A registered repo's entry with `extra` merged in, for the autopilot tests.
fn autopilot_config(defaults: Value, entry: Value) -> (Option<Value>, Settings, Vec<String>) {
    resolve(
        json!({"defaults": defaults, "repos": {"acme/app": app(entry)}}),
        "acme/app",
    )
}

#[test]
fn autopilot_is_off_by_default_and_presets_merge_to_hub() {
    let (config, settings, _) = autopilot_config(json!({}), json!({}));
    let config = config.unwrap();
    assert_eq!(config["autopilot"], false);
    assert_eq!(config["merge"], "person");
    assert!(!settings.autopilot);

    let (config, settings, _) = autopilot_config(json!({}), json!({"autopilot": true}));
    let config = config.unwrap();
    assert_eq!(config["autopilot"], true);
    assert_eq!(config["merge"], "hub");
    assert_eq!(settings.merge, Merge::Hub);
    assert!(settings.autopilot);

    let (config, settings, _) = autopilot_config(json!({"autopilot": true}), json!({}));
    assert_eq!(config.as_ref().unwrap()["merge"], "hub");
    assert_eq!(config.unwrap()["autopilot"], true);
    assert_eq!(settings.merge, Merge::Hub);
}

#[test]
fn stop_at_is_plan_by_default_and_autopilot_presets_it_to_none() {
    let (config, settings, warnings) = autopilot_config(json!({}), json!({}));
    assert_eq!(config.unwrap()["stopAt"], "plan");
    assert_eq!(settings.stop_at, "plan");
    assert!(warnings.is_empty(), "{warnings:?}");

    let (config, settings, _) = autopilot_config(json!({}), json!({"autopilot": true}));
    assert_eq!(config.unwrap()["stopAt"], "none");
    assert_eq!(settings.stop_at, "none");

    let (config, settings, _) = autopilot_config(json!({"autopilot": true}), json!({}));
    assert_eq!(config.unwrap()["stopAt"], "none");
    assert_eq!(settings.stop_at, "none");

    // An unregistered repository keeps the default.
    let (config, settings, _) = resolve(json!({"defaults": {"stopAt": "all"}}), "acme/app");
    assert!(config.is_none());
    assert_eq!(settings.stop_at, "plan");
}

#[test]
fn stop_at_is_settled_the_way_merge_is_against_autopilot() {
    let stop_at = |defaults: Value, entry: Value| {
        let (config, settings, _) = autopilot_config(defaults, entry);
        let config = config.unwrap();
        assert_eq!(config["stopAt"], settings.stop_at, "one answer");
        settings.stop_at
    };
    for value in ["plan", "diff", "all", "none", "plan-only", "plan-then-run"] {
        // The repository's own `stopAt` wins over everything.
        assert_eq!(
            stop_at(
                json!({"stopAt": "all", "autopilot": true}),
                json!({"stopAt": value, "autopilot": true})
            ),
            value
        );
        // Defaults' own, with nothing nearer.
        assert_eq!(stop_at(json!({"stopAt": value}), json!({})), value);
    }
    // The repository's autopilot over defaults' `stopAt`: `true` is `none`.
    assert_eq!(
        stop_at(json!({"stopAt": "diff"}), json!({"autopilot": true})),
        "none"
    );
    // ... and `false` falls back to defaults' `stopAt`, else `plan`.
    assert_eq!(
        stop_at(
            json!({"stopAt": "diff", "autopilot": true}),
            json!({"autopilot": false})
        ),
        "diff"
    );
    assert_eq!(
        stop_at(json!({"autopilot": true}), json!({"autopilot": false})),
        "plan"
    );
    // Defaults' `stopAt` over defaults' autopilot: the same layer, `stopAt` wins.
    assert_eq!(
        stop_at(json!({"stopAt": "plan-only", "autopilot": true}), json!({})),
        "plan-only"
    );
    // A repository can ask for `plan-only` under autopilot, which still presets merge to hub.
    let (config, _, _) =
        autopilot_config(json!({}), json!({"autopilot": true, "stopAt": "plan-only"}));
    let config = config.unwrap();
    assert_eq!(config["stopAt"], "plan-only");
    assert_eq!(config["merge"], "hub");
    // ... and for `plan-then-run`, which lets that merge happen.
    let (config, _, _) = autopilot_config(
        json!({}),
        json!({"autopilot": true, "stopAt": "plan-then-run"}),
    );
    let config = config.unwrap();
    assert_eq!(config["stopAt"], "plan-then-run");
    assert_eq!(config["merge"], "hub");
}

#[test]
fn a_null_or_blank_stop_at_is_absent_in_every_layer() {
    for blank in [json!(null), json!(""), json!("  ")] {
        let (config, settings, warnings) =
            autopilot_config(json!({"stopAt": "all"}), json!({"stopAt": blank}));
        assert_eq!(config.unwrap()["stopAt"], "all", "{blank}");
        assert_eq!(settings.stop_at, "all");
        assert!(warnings.is_empty(), "{blank}: {warnings:?}");
        // A blank default is no default, and so is a blank entry under autopilot's `false`.
        let (config, _, warnings) = autopilot_config(json!({"stopAt": blank}), json!({}));
        assert_eq!(config.unwrap()["stopAt"], "plan", "{blank}");
        assert!(warnings.is_empty(), "{blank}: {warnings:?}");
        let (config, _, _) = autopilot_config(
            json!({"stopAt": "diff"}),
            json!({"stopAt": blank, "autopilot": true}),
        );
        assert_eq!(config.unwrap()["stopAt"], "none");
        let (config, _, _) =
            autopilot_config(json!({"stopAt": blank, "autopilot": true}), json!({}));
        assert_eq!(config.unwrap()["stopAt"], "none");
    }
}

#[test]
fn a_bad_stop_at_is_reported_and_read_as_plan() {
    for bad in [json!("everything"), json!(3), json!(true)] {
        let (config, settings, warnings) = autopilot_config(
            json!({"stopAt": "diff"}),
            json!({"stopAt": bad, "autopilot": true}),
        );
        // The repository's bad value is still the one that was set: no default comes back
        // through it, and autopilot's `none` does not either.
        assert_eq!(config.unwrap()["stopAt"], "plan", "{bad}");
        assert_eq!(settings.stop_at, "plan", "{bad}");
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("stopAt") && w.contains("treated as plan")),
            "no warning for {bad}: {warnings:?}"
        );
    }
    let (config, _, warnings) = autopilot_config(json!({"stopAt": "bogus"}), json!({}));
    assert_eq!(config.unwrap()["stopAt"], "plan");
    assert!(
        warnings.iter().any(|w| w.contains("stopAt")),
        "{warnings:?}"
    );
}

#[test]
fn an_explicit_merge_beats_the_autopilot_preset_in_the_same_or_a_nearer_layer() {
    // Same layer.
    let (config, settings, _) =
        autopilot_config(json!({}), json!({"autopilot": true, "merge": "person"}));
    assert_eq!(config.as_ref().unwrap()["merge"], "person");
    assert_eq!(config.unwrap()["autopilot"], true);
    assert_eq!(settings.merge, Merge::Person);
    // The repository's merge over defaults' autopilot.
    let (config, _, _) = autopilot_config(json!({"autopilot": true}), json!({"merge": "person"}));
    assert_eq!(config.unwrap()["merge"], "person");
    // The repository's autopilot over defaults' merge.
    let (config, _, _) = autopilot_config(json!({"merge": "person"}), json!({"autopilot": true}));
    assert_eq!(config.unwrap()["merge"], "hub");
    // Defaults' merge over defaults' autopilot is the same layer: merge wins.
    let (config, _, _) = autopilot_config(json!({"autopilot": true, "merge": "person"}), json!({}));
    assert_eq!(config.unwrap()["merge"], "person");
    // Defaults' merge alone still works (#853).
    let (config, _, _) = autopilot_config(json!({"merge": "hub"}), json!({}));
    assert_eq!(config.unwrap()["merge"], "hub");
}

#[test]
fn a_repository_can_turn_a_default_autopilot_off() {
    let (config, settings, _) =
        autopilot_config(json!({"autopilot": true}), json!({"autopilot": false}));
    let config = config.unwrap();
    assert_eq!(config["autopilot"], false);
    assert_eq!(config["merge"], "person");
    assert!(!settings.autopilot);
    assert_eq!(settings.merge, Merge::Person);

    // Off falls back to what defaults say about merge.
    let (config, _, _) = autopilot_config(
        json!({"autopilot": true, "merge": "hub"}),
        json!({"autopilot": false}),
    );
    assert_eq!(config.unwrap()["merge"], "hub");
}

#[test]
fn a_bad_merge_stays_person_under_autopilot_and_is_reported() {
    let (config, settings, warnings) =
        autopilot_config(json!({}), json!({"autopilot": true, "merge": "bogus"}));
    let config = config.unwrap();
    assert_eq!(config["autopilot"], true);
    assert_eq!(config["merge"], "person");
    assert_eq!(settings.merge, Merge::Person);
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("merge") && w.contains("treated as person")),
        "{warnings:?}"
    );
}

#[test]
fn a_null_is_a_set_but_invalid_value_and_no_default_comes_back_through_it() {
    let (config, settings, warnings) =
        autopilot_config(json!({"merge": "hub"}), json!({"merge": null}));
    assert_eq!(config.unwrap()["merge"], "person");
    assert_eq!(settings.merge, Merge::Person);
    assert!(
        warnings.iter().any(|w| w.contains("merge null")),
        "{warnings:?}"
    );

    let (config, settings, warnings) =
        autopilot_config(json!({"autopilot": true}), json!({"autopilot": null}));
    let config = config.unwrap();
    assert_eq!(config["autopilot"], false);
    assert_eq!(config["merge"], "person");
    assert!(!settings.autopilot);
    assert_eq!(settings.merge, Merge::Person);
    assert!(
        warnings.iter().any(|w| w.contains("autopilot null")),
        "{warnings:?}"
    );
}

#[test]
fn an_invalid_merge_is_written_back_as_person() {
    for value in [json!("hubb"), json!(true), json!("Hub")] {
        let (config, settings, _) = autopilot_config(json!({}), json!({ "merge": value }));
        assert_eq!(config.unwrap()["merge"], "person", "{value}");
        assert_eq!(settings.merge, Merge::Person);
    }
}

#[test]
fn a_non_boolean_autopilot_is_reported_and_read_as_off() {
    for value in [json!("true"), json!(1), json!("hub")] {
        let (config, settings, warnings) =
            autopilot_config(json!({}), json!({ "autopilot": value }));
        let config = config.unwrap();
        assert_eq!(config["autopilot"], false, "{value}");
        assert_eq!(config["merge"], "person", "{value}");
        assert!(!settings.autopilot);
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("autopilot") && w.contains("treated as false")),
            "no warning for {value}: {warnings:?}"
        );
    }
}

#[test]
fn autopilot_with_merge_person_in_one_layer_is_reported() {
    for (defaults, entry) in [
        (json!({}), json!({"autopilot": true, "merge": "person"})),
        (json!({"autopilot": true, "merge": "person"}), json!({})),
    ] {
        let (_, _, warnings) = autopilot_config(defaults, entry);
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("autopilot") && w.contains("merge wins")),
            "{warnings:?}"
        );
    }
    // A repository's merge over defaults' autopilot is a deliberate override, not a conflict.
    let (_, _, warnings) = autopilot_config(json!({"autopilot": true}), json!({"merge": "person"}));
    assert!(!warnings.iter().any(|w| w.contains("merge wins")));
    // Defaults' merge loses to the repository's own autopilot: the hub does merge, so the
    // defaults' conflict is not reported as if it still decided.
    let (config, _, warnings) = autopilot_config(
        json!({"autopilot": true, "merge": "person"}),
        json!({"autopilot": true}),
    );
    assert_eq!(config.unwrap()["merge"], "hub");
    assert!(
        !warnings.iter().any(|w| w.contains("merge wins")),
        "{warnings:?}"
    );
}

#[test]
fn autopilot_without_max_workers_is_reported() {
    let (_, _, warnings) = autopilot_config(json!({}), json!({"autopilot": true}));
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("autopilot") && w.contains("maxWorkers")),
        "{warnings:?}"
    );
    let (_, _, warnings) = resolve(
        json!({"maxWorkers": 2, "repos": {"acme/app": app(json!({"autopilot": true}))}}),
        "acme/app",
    );
    assert!(
        !warnings.iter().any(|w| w.contains("maxWorkers")),
        "{warnings:?}"
    );
    let (_, _, warnings) = autopilot_config(json!({}), json!({}));
    assert!(!warnings.iter().any(|w| w.contains("maxWorkers")));
}

#[test]
fn an_unregistered_repo_is_never_on_autopilot() {
    let (config, settings, warnings) = resolve(
        json!({"defaults": {"autopilot": true}, "repos": {}}),
        "acme/other",
    );
    assert!(config.is_none());
    assert!(!settings.autopilot);
    assert_eq!(settings.merge, Merge::Person);
    assert!(!warnings.iter().any(|w| w.contains("maxWorkers")));
}

#[test]
fn an_unknown_copilot_review_value_is_reported() {
    for value in [json!("alway"), json!(true)] {
        let (_, _, warnings) = resolve(
            json!({"repos": {"acme/app": {"taskSource": "github", "issueRepo": "acme/app",
                   "issueKeys": {"acme/app": "WID"}, "ide": "code",
                   "copilotReview": value}}}),
            "acme/app",
        );
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("copilotReview") && w.contains("treated as ask")),
            "no warning for {value}: {warnings:?}"
        );
    }
}

#[test]
fn the_resolved_settings_are_spelled_the_way_the_config_file_spells_them() {
    let (_, settings, _) = resolve(
        // Every optional key is set, because several are skipped when absent and a
        // skipped key would pass an "is it spelled right" check for free.
        json!({"hubWake": "poke", "workerWake": "poke2", "agentRunner": "run {prompt}",
               "hubRunner": "start {name}", "reviewerRunner": "read {name}", "worktreePattern": ".wt/{name}",
               "agentResumeRunner": "again {sessionId}", "hubAutoResumeHours": 1,
               "maxWorkers": 3, "stuckAfterMinutes": 30, "readerIdleMinutes": 15, "julesKey": "print-key", "language": "ja",
               "hubResumeRunner": "again {name} {sessionId}",
               "agentEnv": {"K": "v"}, "ide": "code", "startupDashboard": false, "hubServe": false,
               "terminal": {"spawn": "s", "focus": "f", "close": "c", "title": "t"},
               "repos": {}}),
        "acme/app",
    );
    let text = serde_json::to_value(settings).unwrap();
    for key in [
        "hubWake",
        "workerWake",
        "agentRunner",
        "hubRunner",
        "reviewerRunner",
        "agentResumeRunner",
        "hubResumeRunner",
        "worktreePattern",
        "agentEnv",
        "startupDashboard",
        "hubServe",
        "hubAutoResumeHours",
        "maxWorkers",
        "stuckAfterMinutes",
        "readerIdleMinutes",
        "julesKey",
        "language",
    ] {
        assert!(text.get(key).is_some(), "{key} is missing from {text}");
    }
    for key in [
        "hub_wake",
        "worker_wake",
        "agent_runner",
        "hub_runner",
        "reviewer_runner",
        "agent_resume_runner",
        "hub_resume_runner",
        "hub_auto_resume_hours",
        "worktree_pattern",
        "agent_env",
        "startup_dashboard",
        "hub_serve",
        "max_workers",
        "stuck_after_minutes",
        "reader_idle_minutes",
        "jules_key",
    ] {
        assert!(
            text.get(key).is_none(),
            "{key} is still snake_case in {text}"
        );
    }
}

#[test]
fn per_key_documentation_is_dropped_too() {
    // The schema documents individual keys with a `//<key>` sibling, not only with a
    // bare `//`. Both are prose and neither belongs in what a session reads.
    let (config, _, _) = resolve(
        json!({"repos": {"acme/app": {
            "//": "bare prose",
            "//verify": "prose about verify",
            "verify": ["cargo test"],
            "issueCreate": {"//notes": "prose about notes", "command": "x"},
            "taskSource": "github", "issueRepo": "acme/app",
            "issueKeys": {"acme/app": "WID"}, "ide": "code", "language": "ja"
        }}}),
        "acme/app",
    );
    let text = serde_json::to_string(&config.unwrap()).unwrap();
    assert!(!text.contains("prose"), "{text}");
}

#[test]
fn documentation_keys_never_reach_the_reader() {
    let (config, _, _) = resolve(
        json!({"repos": {"acme/app": {
            "//": "prose the session does not need",
            "taskSources": [{"//": "also prose", "type": "github", "issueRepo": "acme/app"}],
            "issueKeys": {"acme/app": "WID"},
            "ide": "code"
        }}}),
        "acme/app",
    );
    let text = serde_json::to_string(&config.unwrap()).unwrap();
    assert!(!text.contains("prose"), "{text}");
}

#[test]
fn a_source_missing_its_required_keys_warns_instead_of_failing() {
    let (config, _, warnings) = resolve(
        json!({"repos": {"acme/app": {"taskSources": [{"type": "jira", "jira": {"project": "ABC"}}],
               "issueKeys": {"acme/app": "WID"}, "ide": "code"}}}),
        "acme/app",
    );
    assert!(config.is_some());
    assert!(
        warnings.iter().any(|w| w.contains("jira.cloudId")),
        "{warnings:?}"
    );
}

#[test]
fn a_duplicated_issue_key_warns() {
    let (_, _, warnings) = resolve(
        json!({"repos": {"acme/app": {
            "taskSources": [{"type": "github", "issueRepo": "acme/app"}],
            "issueKeys": {"acme/app": "WID", "acme/other": "WID"},
            "ide": "code"
        }}}),
        "acme/app",
    );
    assert!(
        warnings.iter().any(|w| w.contains("used more than once")),
        "{warnings:?}"
    );
}

#[test]
fn an_issue_repo_outside_issue_keys_warns_because_its_issues_would_vanish() {
    let (_, _, warnings) = resolve(
        json!({"repos": {"acme/app": {
            "taskSources": [{"type": "github", "issueRepo": "acme/other"}],
            "issueKeys": {"acme/app": "WID"},
            "ide": "code"
        }}}),
        "acme/app",
    );
    assert!(
        warnings.iter().any(|w| w.contains("acme/other")),
        "{warnings:?}"
    );
}

#[test]
fn a_missing_ide_warns() {
    let (_, settings, warnings) = resolve(
        json!({"repos": {"acme/app": {"taskSource": "github", "issueRepo": "acme/app",
               "issueKeys": {"acme/app": "WID"}}}}),
        "acme/app",
    );
    assert!(settings.ide.is_none());
    assert!(warnings.iter().any(|w| w.contains("ide")), "{warnings:?}");
}

#[test]
fn the_repo_key_matches_case_insensitively() {
    let (config, _, _) = resolve(
        json!({"repos": {"Acme/App": {"taskSource": "github", "issueRepo": "Acme/App",
               "issueKeys": {"Acme/App": "WID"}, "ide": "code"}}}),
        "acme/app",
    );
    assert!(config.is_some());
}

#[test]
fn settings_take_the_most_specific_answer() {
    let (_, settings, _) = resolve(
        json!({
            "agentRunner": "codex exec '{prompt}'",
            "notification": {"command": "curl -d {message} https://example.invalid"},
            "defaults": {"agentRunner": "agy run '{prompt}'", "ide": "code"},
            "repos": {"acme/app": {
                "agentRunner": "claude '{prompt}'",
                "taskSource": "github", "issueRepo": "acme/app",
                "issueKeys": {"acme/app": "WID"}, "ide": "studio"
            }}
        }),
        "acme/app",
    );
    assert_eq!(settings.agent_runner.as_deref(), Some("claude '{prompt}'"));
    assert_eq!(settings.ide.as_deref(), Some("studio"));
    assert_eq!(
        settings.notification.template(),
        Some("curl -d {message} https://example.invalid")
    );
}

#[test]
fn a_repo_can_carry_its_own_agent_environment() {
    let (_, settings, _) = resolve(
        json!({"repos": {"acme/app": {"agentEnv": {"CLAUDE_CONFIG_DIR": "/cfg/app"},
               "taskSource": "github", "issueRepo": "acme/app",
               "issueKeys": {"acme/app": "WID"}, "ide": "code"}}}),
        "acme/app",
    );
    assert_eq!(
        settings.agent_env,
        vec![("CLAUDE_CONFIG_DIR".to_string(), "/cfg/app".to_string())]
    );
}

#[test]
fn a_hub_collects_the_dashboard_at_startup_until_somebody_says_not_to() {
    // Nothing configured and no flag: the hub collects, which is what every machine that
    // has never heard of this setting has to keep doing.
    assert!(startup_dashboard(None, None));
    assert!(!startup_dashboard(Some(&json!(false)), None));
    assert!(startup_dashboard(Some(&json!(true)), None));
}

#[test]
fn the_flag_a_hub_was_started_under_outranks_what_the_config_says() {
    // `--no-dashboard` against a config that says collect…
    assert!(!startup_dashboard(Some(&json!(true)), Some("0")));
    // …and `--dashboard` against a config that says don't, which is the case the second
    // flag exists for: a standing preference is not a thing you want to edit twice.
    assert!(startup_dashboard(Some(&json!(false)), Some("1")));
    // Anything that is neither leaves the configured answer standing. The variable is
    // inherited by every process a hub starts, so a mistyped export that reversed a
    // setting would follow the person around all day.
    //
    // Both fixtures, on purpose: an implementation that read every value other than
    // `"1"` as off would satisfy the second on its own, and the pair is what tells
    // "falls through" apart from "unknown means no".
    assert!(startup_dashboard(Some(&json!(true)), Some("no")));
    assert!(!startup_dashboard(Some(&json!(false)), Some("no")));
}

#[test]
fn a_repository_can_keep_its_own_hub_from_collecting_at_startup() {
    // Machine level says collect, this repository says don't: the more specific level
    // wins, as it does for every other setting. A repo whose board is enormous is
    // exactly the one that wants this, and it is the only one that should get it.
    //
    // Asked of the level picker rather than of the resolved `bool`, because the resolved
    // one also answers to `ADJUTANT_STARTUP_DASHBOARD` — and a `cargo test` typed in a
    // hub's own tab inherits that. Split this way the two halves are each checkable on
    // their own: which level wins here, and what the flag does to it above.
    let map = |value: Value| value.as_object().cloned().unwrap();
    let none = Map::new();
    let machine_on = map(json!({"startupDashboard": true}));
    let repo_off = map(json!({"startupDashboard": false}));
    assert_eq!(
        pick_level(&repo_off, &none, &machine_on, "startupDashboard"),
        Some(json!(false))
    );
    // And nothing at the specific level leaves the machine's answer standing, or the
    // setting would only ever be writable per repository.
    assert_eq!(
        pick_level(&none, &none, &machine_on, "startupDashboard"),
        Some(json!(true))
    );
    assert_eq!(pick_level(&none, &none, &none, "startupDashboard"), None);
}

#[test]
fn a_startup_dashboard_that_is_not_a_yes_or_no_is_said_out_loud_and_dropped() {
    // `"false"` the string is the shape somebody writes when they are thinking of the
    // command-line settings around it, and it reads as "set" to a `as_bool` that then
    // says `None`. Dropped either way — but dropped in silence is a person who turned
    // the dashboard off and watched it collect anyway.
    let (_, _, warnings) = resolve(
        json!({"startupDashboard": "false", "repos": {}}),
        "acme/app",
    );
    assert!(
        warnings.iter().any(|w| w.contains("startupDashboard")),
        "{warnings:?}"
    );
    // And what it resolves to once dropped, asked of the decision directly so that no
    // ambient variable can answer for it.
    assert!(startup_dashboard(Some(&json!("false")), None));
}

#[test]
fn machine_settings_stay_out_of_the_repo_config() {
    let (config, _, _) = resolve(
        json!({"repos": {"acme/app": {
            "terminal": {"spawn": "x {command}"}, "agentRunner": "y {prompt}",
            "worktreePattern": ".worktrees/{name}", "startupDashboard": false,
            "taskSource": "github", "issueRepo": "acme/app",
            "issueKeys": {"acme/app": "WID"}, "ide": "code"
        }}}),
        "acme/app",
    );
    let config = config.unwrap();
    for key in [
        "terminal",
        "agentRunner",
        "agentEnv",
        "worktreePattern",
        "notification",
        "startupDashboard",
        "language",
    ] {
        assert!(config.get(key).is_none(), "{key} leaked into config");
    }
}

#[test]
fn a_blank_language_is_none_and_a_non_string_is_reported() {
    for blank in ["", "   "] {
        let (_, settings, warnings) = resolve(a_repo(json!({"language": blank})), "acme/app");
        assert_eq!(settings.language, None, "{blank:?}");
        assert!(warnings.is_empty(), "{warnings:?}");
    }
    let (_, settings, _) = resolve(a_repo(json!({"language": " ja "})), "acme/app");
    assert_eq!(settings.language.as_deref(), Some("ja"));
    let (_, settings, warnings) = resolve(a_repo(json!({"language": 3})), "acme/app");
    assert_eq!(settings.language, None);
    assert!(warning_about(&warnings, "language").contains("a string"));
}

#[test]
fn waking_says_how_and_what_independently() {
    let (_, settings, _) = resolve(
        json!({
            // How to poke is a property of the terminal…
            "wake": "tmux send-keys -t {tty} {line} Enter",
            // …and what to say is a property of the agent, so a repo running a
            // different one restates only that half.
            "defaults": {"ide": "code"},
            "repos": {"acme/app": {
                "workerWake": {"line": "check /adj-outbox"},
                "taskSource": "github", "issueRepo": "acme/app",
                "issueKeys": {"acme/app": "WID"}
            }}
        }),
        "acme/app",
    );
    assert_eq!(
        settings.hub_wake.hook.template(),
        Some("tmux send-keys -t {tty} {line} Enter")
    );
    assert_eq!(settings.hub_wake.line, None);
    assert_eq!(settings.hub_wake.line_or("default"), "default");

    // The worker inherits the machine's poke and overrides only the sentence.
    assert_eq!(
        settings.worker_wake.hook.template(),
        Some("tmux send-keys -t {tty} {line} Enter")
    );
    assert_eq!(settings.worker_wake.line_or("default"), "check /adj-outbox");
}

#[test]
fn a_repo_can_be_woken_a_different_way_from_the_machine_default() {
    let (_, settings, _) = resolve(
        json!({
            "wake": "wake-tab {tty} {line}",
            "repos": {"acme/app": {
                "hubWake": {"command": "curl -s -d {line} http://localhost:9/poke",
                            "line": "check the inbox"},
                "taskSource": "github", "issueRepo": "acme/app",
                "issueKeys": {"acme/app": "WID"}, "ide": "code"
            }}
        }),
        "acme/app",
    );
    assert_eq!(
        settings.hub_wake.hook.template(),
        Some("curl -s -d {line} http://localhost:9/poke")
    );
    assert_eq!(settings.hub_wake.line_or("x"), "check the inbox");
}

#[test]
fn waking_can_be_turned_off_in_either_form() {
    let (_, a, _) = resolve(json!({"wake": false}), "acme/app");
    assert!(a.hub_wake.hook.is_off());
    let (_, b, _) = resolve(json!({"hubWake": {"command": false}}), "acme/app");
    assert!(b.hub_wake.hook.is_off());
    // …and turning one direction off leaves the other alone.
    let (_, c, _) = resolve(
        json!({"wake": "poke {pid}", "workerWake": false}),
        "acme/app",
    );
    assert!(c.worker_wake.hook.is_off());
    assert_eq!(c.hub_wake.hook.template(), Some("poke {pid}"));
}

#[test]
fn a_notification_given_as_a_bare_string_works_too() {
    let (_, settings, _) = resolve(json!({"notification": "printf '\\a'"}), "acme/app");
    assert_eq!(settings.notification.template(), Some("printf '\\a'"));
}

#[test]
fn a_non_array_task_sources_warns_rather_than_panicking() {
    let (_, _, warnings) = resolve(
        json!({"repos": {"acme/app": {"taskSources": "github", "ide": "code"}}}),
        "acme/app",
    );
    assert!(
        warnings.iter().any(|w| w.contains("not an array")),
        "{warnings:?}"
    );
}

/// A registered repo, so the interesting warnings are the only ones in the list.
fn a_repo(extra: Value) -> Value {
    let mut entry = json!({
        "taskSource": "github", "issueRepo": "acme/app",
        "issueKeys": {"acme/app": "WID"}, "ide": "code"
    });
    let map = entry.as_object_mut().unwrap();
    for (k, v) in extra.as_object().unwrap() {
        map.insert(k.clone(), v.clone());
    }
    json!({
        "hubWake": {"command": "tmux send-keys {line}"},
        "repos": {"acme/app": entry}
    })
}

fn warning_about(warnings: &[String], needle: &str) -> String {
    warnings
        .iter()
        .find(|w| w.contains(needle))
        .unwrap_or_else(|| panic!("nothing said about {needle}: {warnings:?}"))
        .clone()
}

#[test]
fn the_long_form_of_notification_can_be_turned_off() {
    // The short form has always been able to say "off". The long form dropped the
    // `false` on the floor and ran the built-in notifier anyway, which is the one
    // answer the person writing it was trying to prevent.
    let (_, settings, _) = resolve(
        a_repo(json!({"notification": {"command": false}})),
        "acme/app",
    );
    assert!(
        settings.notification.is_off(),
        "{:?}",
        settings.notification
    );

    let (_, settings, _) = resolve(
        a_repo(json!({"notification": {"command": "say hi"}})),
        "acme/app",
    );
    assert_eq!(settings.notification.template(), Some("say hi"));
}

#[test]
fn a_config_of_the_wrong_shape_says_so_instead_of_vanishing() {
    // `repos` as an array resolved to "this repository is not registered", which is
    // also what a correct config for a different repository looks like.
    let (config, _, warnings) = resolve(json!({"repos": [{"acme/app": {}}]}), "acme/app");
    assert!(config.is_none());
    assert!(warning_about(&warnings, "repos").contains("an array"));

    let (_, _, warnings) = resolve(json!({"repos": {"acme/app": "github"}}), "acme/app");
    assert!(warning_about(&warnings, "entry").contains("a string"));
}

#[test]
fn a_setting_of_the_wrong_shape_says_so_instead_of_being_dropped() {
    let (_, settings, warnings) = resolve(
        a_repo(json!({"terminal": "iterm", "hubRunner": 5})),
        "acme/app",
    );
    assert!(warning_about(&warnings, "terminal").contains("a string"));
    assert!(warning_about(&warnings, "hubRunner").contains("a number"));
    // Still dropped — a half-understood setting is worse than none. What changed is
    // that the person is told.
    assert_eq!(settings.terminal.spawn, None);
    assert_eq!(settings.hub_runner, None);

    let (_, _, warnings) = resolve(a_repo(json!({"terminal": {"title": 5}})), "acme/app");
    assert!(warning_about(&warnings, "terminal.title").contains("a number"));

    let (_, _, warnings) = resolve(a_repo(json!({"terminal": {"close": 5}})), "acme/app");
    assert!(warning_about(&warnings, "terminal.close").contains("a number"));
}

#[test]
fn closing_a_tab_is_a_template_like_opening_one() {
    // Reaching the struct and being in the shape table are two independent additions: a
    // field the table has never heard of reads a string perfectly well and says nothing
    // at all about the config that put a number there.
    let (_, settings, warnings) = resolve(
        a_repo(json!({"terminal": {"close": "close-tab {tty}"}})),
        "acme/app",
    );
    assert_eq!(settings.terminal.close.template(), Some("close-tab {tty}"));
    assert!(warnings.is_empty(), "{warnings:?}");

    // And off is its own answer rather than a missing one: read as unset, `false`
    // would hand the tab to the built-in closer, which is the opposite of what it says.
    let (_, settings, warnings) =
        resolve(a_repo(json!({"terminal": {"close": false}})), "acme/app");
    assert!(settings.terminal.close.is_off());
    assert_eq!(settings.terminal.close.template(), None);
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn an_env_key_that_is_not_a_variable_name_never_reaches_a_command_line() {
    // `env K=V …` is built as a shell line, so a `;` in a key is a command separator in
    // front of every worker this repository ever starts.
    let (_, settings, warnings) = resolve(
        a_repo(json!({"agentEnv": {"OK_ONE": "v", "BAD;touch /tmp/pwned": "v", "N": 5}})),
        "acme/app",
    );
    assert_eq!(
        settings.agent_env,
        vec![("OK_ONE".to_string(), "v".to_string())]
    );
    assert!(warning_about(&warnings, "BAD").contains("not a variable name"));
    assert!(warning_about(&warnings, "agentEnv N").contains("a number"));
}

#[test]
fn a_hub_runner_with_nowhere_to_put_the_name_is_called_out() {
    let (_, _, warnings) = resolve(a_repo(json!({"hubRunner": "myagent --resume"})), "acme/app");
    assert!(warning_about(&warnings, "hubRunner").contains("{name}"));
    assert!(warning_about(&warnings, "hubRunner").contains("still runs"));

    let (_, _, warnings) = resolve(
        a_repo(json!({"hubRunner": "myagent -n {name}"})),
        "acme/app",
    );
    assert!(
        !warnings.iter().any(|w| w.contains("hubRunner")),
        "{warnings:?}"
    );
}

#[test]
fn the_auto_resume_window_is_hours_and_falls_back_when_it_cannot_be_one() {
    let (_, settings, _) = resolve(a_repo(json!({})), "acme/app");
    assert_eq!(
        settings.hub_auto_resume_hours,
        DEFAULT_HUB_AUTO_RESUME_HOURS
    );

    let (_, settings, warnings) = resolve(a_repo(json!({"hubAutoResumeHours": 0.5})), "acme/app");
    assert_eq!(settings.hub_auto_resume_hours, 0.5);
    assert!(
        !warnings.iter().any(|w| w.contains("hubAutoResumeHours")),
        "{warnings:?}"
    );

    let (_, settings, warnings) = resolve(a_repo(json!({"hubAutoResumeHours": 0})), "acme/app");
    assert_eq!(settings.hub_auto_resume_hours, 0.0);
    assert!(warnings.is_empty() || !warnings.iter().any(|w| w.contains("hubAutoResume")));

    let (_, settings, warnings) = resolve(a_repo(json!({"hubAutoResumeHours": -1})), "acme/app");
    assert_eq!(
        settings.hub_auto_resume_hours,
        DEFAULT_HUB_AUTO_RESUME_HOURS
    );
    assert!(warning_about(&warnings, "hubAutoResumeHours").contains("0 or more"));

    let (_, settings, warnings) = resolve(a_repo(json!({"hubAutoResumeHours": "3"})), "acme/app");
    assert_eq!(
        settings.hub_auto_resume_hours,
        DEFAULT_HUB_AUTO_RESUME_HOURS
    );
    assert!(warning_about(&warnings, "hubAutoResumeHours").contains("a number"));
}

#[test]
fn the_stuck_threshold_is_minutes_and_falls_back_when_it_cannot_be_one() {
    let (_, settings, _) = resolve(a_repo(json!({})), "acme/app");
    assert_eq!(settings.stuck_after_minutes, DEFAULT_STUCK_AFTER_MINUTES);
    let (_, settings, _) = resolve(a_repo(json!({"stuckAfterMinutes": 0})), "acme/app");
    assert_eq!(settings.stuck_after_minutes, 0.0);
    let (_, settings, warnings) = resolve(a_repo(json!({"stuckAfterMinutes": -5})), "acme/app");
    assert_eq!(settings.stuck_after_minutes, DEFAULT_STUCK_AFTER_MINUTES);
    assert!(warning_about(&warnings, "stuckAfterMinutes").contains("0 or more"));
}

#[test]
fn the_reader_idle_threshold_is_minutes_and_falls_back_when_it_cannot_be_one() {
    let (_, settings, _) = resolve(a_repo(json!({})), "acme/app");
    assert_eq!(settings.reader_idle_minutes, DEFAULT_READER_IDLE_MINUTES);
    let (_, settings, _) = resolve(a_repo(json!({"readerIdleMinutes": 0})), "acme/app");
    assert_eq!(settings.reader_idle_minutes, 0.0);
    let (_, settings, warnings) = resolve(a_repo(json!({"readerIdleMinutes": -5})), "acme/app");
    assert_eq!(settings.reader_idle_minutes, DEFAULT_READER_IDLE_MINUTES);
    assert!(warning_about(&warnings, "readerIdleMinutes").contains("0 or more"));
}

#[test]
fn the_worker_limit_is_a_whole_number_and_anything_else_means_no_limit() {
    let (_, settings, _) = resolve(a_repo(json!({})), "acme/app");
    assert_eq!(settings.max_workers, None);

    let (_, settings, warnings) = resolve(a_repo(json!({"maxWorkers": 4})), "acme/app");
    assert_eq!(settings.max_workers, Some(4));
    assert!(
        !warnings.iter().any(|w| w.contains("maxWorkers")),
        "{warnings:?}"
    );

    for bad in [json!(0), json!(-1), json!(2.5)] {
        let (_, settings, warnings) = resolve(a_repo(json!({"maxWorkers": bad})), "acme/app");
        assert_eq!(settings.max_workers, None, "{bad}");
        assert!(warning_about(&warnings, "maxWorkers").contains("1 or more"));
    }

    let (_, settings, warnings) = resolve(a_repo(json!({"maxWorkers": "4"})), "acme/app");
    assert_eq!(settings.max_workers, None);
    assert!(warning_about(&warnings, "maxWorkers").contains("a number"));
}

#[test]
fn a_resume_runner_that_cannot_be_told_the_session_is_called_out() {
    let (_, settings, warnings) = resolve(
        a_repo(json!({"hubResumeRunner": "myagent --continue",
                      "agentResumeRunner": "myagent resume {sessionId}"})),
        "acme/app",
    );
    assert!(warning_about(&warnings, "hubResumeRunner").contains("{sessionId}"));
    assert!(
        !warnings.iter().any(|w| w.contains("agentResumeRunner")),
        "{warnings:?}"
    );
    assert_eq!(
        settings.agent_resume_runner.as_deref(),
        Some("myagent resume {sessionId}")
    );
}

#[test]
fn the_editor_is_answered_once_not_twice() {
    // `ide` describes the machine, like `terminal` and `notification`. Left in the
    // per-repo config as well, `adj config` gave two answers that could disagree.
    let (config, settings, _) = resolve(a_repo(json!({})), "acme/app");
    assert_eq!(settings.ide.as_deref(), Some("code"));
    assert!(config.unwrap().get("ide").is_none());
}

#[test]
fn one_repo_changing_its_tab_title_keeps_the_machines_terminal() {
    // Picked whole, this entry dropped `spawn` and `focus` for that repository — and
    // the symptom of a missing `spawn` is a tab that never opens.
    let (_, settings, _) = resolve(
        json!({
            "terminal": {"spawn": "tmux new-window -c {cwd} {command}", "focus": "raise {pid}",
                         "close": "close-tab {tty}"},
            "repos": {"acme/app": {
                "taskSource": "github", "issueRepo": "acme/app",
                "issueKeys": {"acme/app": "WID"}, "ide": "code",
                "terminal": {"title": "tmux rename-window {title}"}
            }}
        }),
        "acme/app",
    );
    assert_eq!(
        settings.terminal.spawn.as_deref(),
        Some("tmux new-window -c {cwd} {command}")
    );
    assert_eq!(settings.terminal.focus.as_deref(), Some("raise {pid}"));
    assert_eq!(settings.terminal.close.template(), Some("close-tab {tty}"));
    assert_eq!(
        settings.terminal.title.template(),
        Some("tmux rename-window {title}")
    );
}

#[test]
fn a_repo_changing_only_the_sentence_keeps_the_machines_wake() {
    // The same rule `Wake::resolve` applies between `wake` and `hubWake` has to apply
    // between the levels, or a repository that changes what is *said* silently throws
    // away how this machine *pokes*.
    let (_, settings, _) = resolve(
        a_repo(json!({"hubWake": {"line": "look in your inbox"}})),
        "acme/app",
    );
    assert_eq!(
        settings.hub_wake.hook.template(),
        Some("tmux send-keys {line}")
    );
    assert_eq!(settings.hub_wake.line_or("built-in"), "look in your inbox");

    // A bare value still replaces outright: it names a whole mechanism, and merging it
    // into an object would invent a setting nobody wrote.
    let (_, settings, _) = resolve(a_repo(json!({"hubWake": false})), "acme/app");
    assert!(settings.hub_wake.hook.is_off());
}

#[test]
fn the_sentence_being_the_wrong_type_is_reported_like_everything_else() {
    let (_, settings, warnings) = resolve(a_repo(json!({"hubWake": {"line": 5}})), "acme/app");
    assert!(warning_about(&warnings, "hubWake.line").contains("a number"));
    assert_eq!(settings.hub_wake.line, None);
}

#[test]
fn terminal_tmux_preset_resolves() {
    let (_, settings, warnings) =
        resolve(a_repo(json!({"terminal": {"preset": "tmux"}})), "acme/app");
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(settings.terminal.is_tmux());
    assert_eq!(settings.terminal.preset.as_deref(), Some("tmux"));
    assert_eq!(settings.terminal.tmux_session(), "adjutant");
    assert_eq!(settings.terminal.tmux_socket(), None);
}

#[test]
fn no_preset_resolves_to_tmux() {
    let (_, settings, warnings) = resolve(a_repo(json!({})), "acme/app");
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(settings.terminal.is_tmux());
    assert_eq!(settings.terminal.preset.as_deref(), Some("tmux"));
    assert_eq!(settings.terminal.tmux_session(), "adjutant");
    for blank in [json!(null), json!("")] {
        let (_, settings, warnings) =
            resolve(a_repo(json!({"terminal": {"preset": blank}})), "acme/app");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(settings.terminal.preset.as_deref(), Some("tmux"));
    }
}

#[test]
fn the_iterm2_preset_resolves_to_iterm2() {
    let (_, settings, warnings) = resolve(
        a_repo(json!({"terminal": {"preset": "iterm2"}})),
        "acme/app",
    );
    assert!(!settings.terminal.is_tmux());
    assert_eq!(settings.terminal.preset.as_deref(), Some("iterm2"));
    assert_eq!(settings.terminal.session, None);
    #[cfg(target_os = "macos")]
    assert!(warnings.is_empty(), "{warnings:?}");
    #[cfg(not(target_os = "macos"))]
    assert!(
        warnings
            .iter()
            .any(|w| w
                .contains("terminal.preset \"iterm2\" drives iTerm2, which runs only on macOS")),
        "{warnings:?}"
    );
}

#[test]
fn an_unknown_preset_warns_and_falls_back_to_tmux() {
    let (_, settings, warnings) =
        resolve(a_repo(json!({"terminal": {"preset": "kitty"}})), "acme/app");
    assert!(settings.terminal.is_tmux());
    assert_eq!(settings.terminal.preset.as_deref(), Some("tmux"));
    assert_eq!(settings.terminal.tmux_session(), "adjutant");
    assert!(
        warnings.iter().any(|w| w
            .contains("terminal.preset \"kitty\" is not a preset (tmux or iterm2): using tmux")),
        "{warnings:?}"
    );
}

#[test]
fn a_preset_of_the_wrong_shape_warns_and_resolves_to_tmux() {
    let (_, settings, warnings) = resolve(a_repo(json!({"terminal": {"preset": 3}})), "acme/app");
    assert_eq!(settings.terminal.preset.as_deref(), Some("tmux"));
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("terminal.preset is a number but has to be a string: ignored")),
        "{warnings:?}"
    );
}

#[test]
fn a_spawn_template_still_wins_over_the_default_preset() {
    let (_, settings, _) = resolve(
        a_repo(json!({"terminal": {"spawn": "open-tab {command}"}})),
        "acme/app",
    );
    assert_eq!(
        crate::infra::terminal::backend_name(&settings.terminal),
        "custom"
    );
}

#[test]
fn the_tmux_session_and_socket_a_hub_exports_win_over_the_file() {
    let raw = a_repo(
        json!({"terminal": {"preset": "tmux", "session": "from-file", "socket": "file-sock"}}),
    );
    let env = ResolveEnv {
        tmux_session: Some("hub-session".into()),
        tmux_socket: Some("hub-sock".into()),
        ..ResolveEnv::default()
    };
    let (_, _, settings, warnings) = resolve_from_value(&raw, "acme/app", &env);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(settings.terminal.tmux_session(), "hub-session");
    assert_eq!(settings.terminal.tmux_socket(), Some("hub-sock"));
    // Blank is not an answer: the file stands.
    let blank = ResolveEnv {
        tmux_session: Some("  ".into()),
        tmux_socket: Some("".into()),
        ..ResolveEnv::default()
    };
    let (_, _, settings, _) = resolve_from_value(&raw, "acme/app", &blank);
    assert_eq!(settings.terminal.tmux_session(), "from-file");
    assert_eq!(settings.terminal.tmux_socket(), Some("file-sock"));
}

#[test]
fn terminal_tmux_object_with_custom_session_and_socket() {
    let (_, settings, warnings) = resolve(
        a_repo(json!({
            "terminal": {
                "preset": "tmux",
                "session": "custom-session",
                "socket": "custom-sock",
                "focus": "adj tmux focus {pid}"
            }
        })),
        "acme/app",
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(settings.terminal.is_tmux());
    assert_eq!(settings.terminal.tmux_session(), "custom-session");
    assert_eq!(settings.terminal.tmux_socket(), Some("custom-sock"));
    assert_eq!(
        settings.terminal.focus.as_deref(),
        Some("adj tmux focus {pid}")
    );
}

#[test]
fn terminal_preset_overlays_with_nested_object() {
    let config = json!({
        "terminal": { "preset": "tmux" },
        "defaults": {
            "terminal": { "socket": "shared-socket" },
            "ide": "code"
        },
        "repos": {
            "acme/app": {
                "taskSource": "github",
                "issueRepo": "acme/app",
                "issueKeys": { "acme/app": "WID" }
            }
        }
    });
    let (_, settings, warnings) = resolve(config, "acme/app");
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(settings.terminal.is_tmux());
    assert_eq!(settings.terminal.tmux_socket(), Some("shared-socket"));
    assert_eq!(settings.terminal.tmux_session(), "adjutant");
}

#[test]
fn terminal_attach_is_read_and_a_non_string_is_warned_about() {
    let (_, settings, warnings) = resolve(
        a_repo(json!({"terminal": {"attach": "open-term {session}"}})),
        "acme/app",
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(
        settings.terminal.attach.as_deref(),
        Some("open-term {session}")
    );
    let (_, settings, warnings) = resolve(a_repo(json!({"terminal": {"attach": 3}})), "acme/app");
    assert_eq!(settings.terminal.attach, None);
    assert!(
        warnings.iter().any(|w| w.contains("terminal.attach")),
        "{warnings:?}"
    );
}

fn app(extra: Value) -> Value {
    let mut entry = json!({"taskSource": "github", "issueRepo": "acme/app",
        "issueKeys": {"acme/app": "WID"}, "ide": "code"});
    entry
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    entry
}

#[test]
fn the_task_keys_are_typed_settings_on_a_registered_repo() {
    let (config, settings, _) = resolve(
        json!({"repos": {"acme/app": app(json!({
            "copilotReview": "always", "reviewEngine": "codex", "verify": ["make check", 3]
        }))}}),
        "acme/app",
    );
    assert_eq!(settings.copilot_review, CopilotReview::Always);
    assert_eq!(settings.review_engine, ReviewEngine::Codex);
    assert_eq!(
        settings.verify,
        vec!["make check".to_string(), "3".to_string()]
    );
    assert_eq!(settings.issue_keys["acme/app"], "WID");
    assert_eq!(settings.task_sources.len(), 1);
    assert_eq!(
        settings.task_sources[0]["worktreeName"],
        DEFAULT_WORKTREE_NAME
    );
    assert_eq!(
        Value::Array(settings.task_sources.clone()),
        config.unwrap()["taskSources"]
    );
}

#[test]
fn an_unknown_copilot_review_value_is_read_as_ask() {
    let (_, settings, _) = resolve(
        json!({"repos": {"acme/app": app(json!({"copilotReview": "alway"}))}}),
        "acme/app",
    );
    assert_eq!(settings.copilot_review, CopilotReview::Ask);
}

#[test]
fn merge_is_read_as_hub_only_when_it_says_hub() {
    for (value, expected) in [
        (json!("hub"), Merge::Hub),
        (json!("person"), Merge::Person),
        (json!("Hub"), Merge::Person),
        (json!("hubb"), Merge::Person),
        (json!(true), Merge::Person),
    ] {
        let (_, settings, _) = resolve(
            json!({"repos": {"acme/app": app(json!({"merge": value}))}}),
            "acme/app",
        );
        assert_eq!(settings.merge, expected, "{value}");
    }
    let (_, settings, _) = resolve(json!({"repos": {"acme/app": app(json!({}))}}), "acme/app");
    assert_eq!(settings.merge, Merge::Person);
    assert_eq!(Merge::Hub.as_str(), "hub");
    assert_eq!(Merge::Person.as_str(), "person");
}

#[test]
fn a_review_engine_that_is_not_one_of_the_three_is_kept_as_configured() {
    for (value, text) in [
        (json!("sometimes"), "\"sometimes\""),
        (json!(3), "3"),
        (json!(null), "null"),
    ] {
        let (_, settings, _) = resolve(
            json!({"repos": {"acme/app": app(json!({"reviewEngine": value}))}}),
            "acme/app",
        );
        assert_eq!(
            settings.review_engine,
            ReviewEngine::Other(text.to_string())
        );
        assert_eq!(settings.review_engine.as_str(), text);
    }
}

#[test]
fn copilot_review_is_inherited_from_defaults() {
    let (_, settings, _) = resolve(
        json!({"defaults": {"copilotReview": "never", "reviewEngine": "claude"},
               "repos": {"acme/app": app(json!({}))}}),
        "acme/app",
    );
    assert_eq!(settings.copilot_review, CopilotReview::Never);
    assert_eq!(settings.review_engine, ReviewEngine::Claude);
}

#[test]
fn an_unregistered_repo_keeps_the_built_in_task_keys() {
    let (config, settings, _) = resolve(
        json!({"defaults": {"copilotReview": "never", "reviewEngine": "codex", "verify": ["x"]},
               "repos": {}}),
        "acme/app",
    );
    assert!(config.is_none());
    assert_eq!(settings.copilot_review, CopilotReview::Ask);
    assert_eq!(settings.review_engine, ReviewEngine::Auto);
    assert!(settings.verify.is_empty());
    assert!(settings.issue_keys.is_empty());
    assert!(settings.task_sources.is_empty());
}

#[test]
fn review_tuning_is_merged_per_engine_with_the_entry_over_defaults() {
    let (config, settings, warnings) = resolve(
        json!({"defaults": {"reviewModel": {"claude": "opus", "codex": "gpt-5"},
                     "reviewReasoningEffort": {"codex": "high"}},
        "repos": {"acme/app": app(json!({
            "reviewModel": {"claude": "sonnet"},
            "reviewReasoningEffort": {"codex": null, "claude": "max"}
        }))}}),
        "acme/app",
    );
    assert!(
        !warnings.iter().any(|w| w.contains("review")),
        "{warnings:?}"
    );
    assert_eq!(
        settings.review_tunings.claude.model.as_deref(),
        Some("sonnet")
    );
    assert_eq!(
        settings.review_tunings.codex.model.as_deref(),
        Some("gpt-5")
    );
    assert_eq!(
        settings.review_tunings.claude.reasoning_effort.as_deref(),
        Some("max")
    );
    // A null in the entry clears what `defaults` gave that engine.
    assert_eq!(settings.review_tunings.codex.reasoning_effort, None);
    let config = config.unwrap();
    assert_eq!(
        config["reviewModel"],
        json!({"claude": "sonnet", "codex": "gpt-5"})
    );
    assert_eq!(config["reviewReasoningEffort"], json!({"claude": "max"}));
}

#[test]
fn no_review_tuning_passes_nothing() {
    let (config, settings, _) = resolve(json!({"repos": {"acme/app": app(json!({}))}}), "acme/app");
    assert_eq!(settings.review_tunings, ReviewTunings::default());
    let config = config.unwrap();
    assert!(config.get("reviewModel").is_none());
    assert!(config.get("reviewReasoningEffort").is_none());
}

#[test]
fn a_blank_review_model_is_the_same_as_none() {
    let (_, settings, warnings) = resolve(
        json!({"repos": {"acme/app": app(json!({"reviewModel": {"claude": "  "}}))}}),
        "acme/app",
    );
    assert_eq!(settings.review_tunings.claude, ReviewTuning::default());
    assert!(!warnings.iter().any(|w| w.contains("reviewModel")));

    // Unset, not cleared: what `defaults` gave the engine still stands.
    let (_, settings, _) = resolve(
        json!({"defaults": {"reviewModel": {"claude": "opus"}},
               "repos": {"acme/app": app(json!({"reviewModel": {"claude": ""}}))}}),
        "acme/app",
    );
    assert_eq!(
        settings.review_tunings.claude.model.as_deref(),
        Some("opus")
    );
}

#[test]
fn a_bad_review_tuning_value_is_refused_and_said() {
    let (_, settings, warnings) = resolve(
        json!({"defaults": {"reviewModel": "sonnet"},
        "repos": {"acme/app": app(json!({
            "reviewModel": {"claude": "-rf", "codex": 5, "gemini": "flash"},
            "reviewReasoningEffort": {"claude": "minimal", "codex": "high; rm"}
        }))}}),
        "acme/app",
    );
    let has = |needle: &str| warnings.iter().any(|w| w.contains(needle));
    assert!(
        has("defaults.reviewModel is a string but has to be an object"),
        "{warnings:?}"
    );
    assert!(
        has("reviewModel.gemini is not a review engine"),
        "{warnings:?}"
    );
    assert!(
        has("reviewModel.claude is ignored: refused model name"),
        "{warnings:?}"
    );
    assert!(
        has("reviewModel.codex is a number but has to be a string"),
        "{warnings:?}"
    );
    assert!(
        has("reviewReasoningEffort.claude is ignored"),
        "{warnings:?}"
    );
    assert!(
        has("reviewReasoningEffort.codex is ignored"),
        "{warnings:?}"
    );

    let claude = &settings.review_tunings.claude;
    assert_eq!(claude.model, None);
    assert_eq!(claude.reasoning_effort, None);
    // The two of its own, and `defaults.reviewModel`, which every engine lost.
    assert_eq!(claude.refused.len(), 3);
    let codex = &settings.review_tunings.codex;
    assert_eq!(codex.model, None);
    assert_eq!(codex.reasoning_effort, None);
    assert_eq!(codex.refused.len(), 3);
}

#[test]
fn a_codex_effort_is_any_lowercase_word_and_a_claude_one_is_the_agent_tools_list() {
    let (_, settings, warnings) = resolve(
        json!({"repos": {"acme/app": app(json!({
            "reviewReasoningEffort": {"claude": "xhigh", "codex": "minimal"}
        }))}}),
        "acme/app",
    );
    assert!(
        !warnings.iter().any(|w| w.contains("review")),
        "{warnings:?}"
    );
    assert_eq!(
        settings.review_tunings.claude.reasoning_effort.as_deref(),
        Some("xhigh")
    );
    assert_eq!(
        settings.review_tunings.codex.reasoning_effort.as_deref(),
        Some("minimal")
    );
}

#[test]
fn a_value_that_is_not_a_string_leaves_the_inherited_one_standing() {
    let (_, settings, warnings) = resolve(
        json!({"defaults": {"reviewModel": {"claude": "opus"}},
               "repos": {"acme/app": app(json!({"reviewModel": {"claude": 5}}))}}),
        "acme/app",
    );
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("reviewModel.claude is a number but has to be a string")),
        "{warnings:?}"
    );
    let claude = &settings.review_tunings.claude;
    assert_eq!(claude.model.as_deref(), Some("opus"));
    assert_eq!(claude.refused.len(), 1);
    assert!(settings.review_tunings.codex.refused.is_empty());
}

#[test]
fn agy_takes_a_review_model_and_no_reasoning_effort() {
    let (config, settings, warnings) = resolve(
        json!({"defaults": {"reviewReasoningEffort": {"agy": "high"}},
        "repos": {"acme/app": app(json!({
            "reviewModel": {"agy": "gemini-4-hydrogen-high"},
            "reviewReasoningEffort": {"agy": " "}
        }))}}),
        "acme/app",
    );
    let agy = &settings.review_tunings.agy;
    assert_eq!(agy.model.as_deref(), Some("gemini-4-hydrogen-high"));
    assert_eq!(agy.reasoning_effort, None);
    assert_eq!(agy.refused.len(), 1, "{:?}", agy.refused);
    assert!(agy.refused[0].starts_with("defaults.reviewReasoningEffort.agy is ignored"));
    assert!(agy.refused[0].contains("part of its model name"));
    assert!(warnings.contains(&agy.refused[0]), "{warnings:?}");
    assert!(config.unwrap().get("reviewReasoningEffort").is_none());
    assert!(settings.review_tunings.claude.refused.is_empty());

    // A dropped key is lost by agy as by the others.
    let (_, settings, warnings) = resolve(
        json!({"repos": {"acme/app": app(json!({"reviewModel": 5}))}}),
        "acme/app",
    );
    assert_eq!(settings.review_tunings.agy.refused.len(), 1);
    assert!(
        warnings.iter().any(|w| w.contains("(claude, codex, agy)")),
        "{warnings:?}"
    );
}

#[test]
fn persona_dir_is_a_machine_setting_read_from_the_top_level_alone_and_always_absolute() {
    let of = |raw: serde_json::Value| super::persona_dir::persona_dir_of(&raw);
    assert_eq!(of(json!({})), Ok(None));
    assert_eq!(of(json!({"personaDir": null})), Ok(None));
    assert_eq!(of(json!({"personaDir": "  "})), Ok(None));
    assert_eq!(
        of(json!({"personaDir": "/srv/faces"})),
        Ok(Some("/srv/faces".to_string()))
    );
    let home = crate::infra::paths::home_dir()
        .to_string_lossy()
        .to_string();
    assert_eq!(
        of(json!({"personaDir": "~/faces"})),
        Ok(Some(format!("{home}/faces")))
    );
    assert!(
        of(json!({"personaDir": "faces"}))
            .unwrap_err()
            .contains("relative")
    );
    assert!(
        of(json!({"personaDir": 3}))
            .unwrap_err()
            .contains("has to be a string")
    );
    // A repository entry or `defaults` cannot move it.
    assert_eq!(
        of(json!({"defaults": {"personaDir": "/a"}, "repos": {"acme/app": {"personaDir": "/b"}}})),
        Ok(None)
    );
}

#[test]
fn a_config_that_cannot_be_read_is_an_error_for_persona_dir_and_only_a_missing_one_is_no_setting() {
    let sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    // A directory where the file should be: the read fails, and that is not "no file".
    let _config = crate::testing::EnvVar::set(&sandbox, crate::infra::env::CONFIG_ENV, dir.path());
    assert!(super::persona_dir().unwrap_err().contains("cannot read"));
    // A link to nothing is a config that is there and cannot be read.
    #[cfg(unix)]
    {
        let dangling = dir.path().join("dangling.json");
        std::os::unix::fs::symlink(dir.path().join("moved.json"), &dangling).unwrap();
        let _config =
            crate::testing::EnvVar::set(&sandbox, crate::infra::env::CONFIG_ENV, &dangling);
        assert!(
            super::persona_dir()
                .unwrap_err()
                .contains("link to nothing")
        );
    }
    let missing = dir.path().join("nothing.json");
    let _config = crate::testing::EnvVar::set(&sandbox, crate::infra::env::CONFIG_ENV, &missing);
    assert_eq!(super::persona_dir(), Ok(None));
}

#[test]
fn a_config_whose_top_level_is_not_an_object_is_an_error_for_persona_dir() {
    for raw in [json!([]), json!("x"), json!(3), json!(null)] {
        assert!(super::persona_dir::persona_dir_of(&raw).is_err(), "{raw}");
    }
}

#[test]
fn self_review_names_a_skill_or_an_agent() {
    for (value, expected) in [
        (
            json!({"skill": "my-code-review"}),
            SelfReview::Skill {
                name: "my-code-review".into(),
                args: None,
            },
        ),
        (
            json!({"skill": "my-code-review", "args": "--no-comment"}),
            SelfReview::Skill {
                name: "my-code-review".into(),
                args: Some("--no-comment".into()),
            },
        ),
        (
            json!({"agent": "my-reviewer"}),
            SelfReview::Agent {
                name: "my-reviewer".into(),
            },
        ),
        (
            json!({"skill": "my-code-review", "args": "--a\n\t--b"}),
            SelfReview::Skill {
                name: "my-code-review".into(),
                args: Some("--a\n\t--b".into()),
            },
        ),
        // Inner null and blank strings are absent.
        (
            json!({"skill": "my-code-review", "agent": null, "args": "  "}),
            SelfReview::Skill {
                name: "my-code-review".into(),
                args: None,
            },
        ),
        (
            json!({"skill": " ", "agent": "plugin:my-reviewer"}),
            SelfReview::Agent {
                name: "plugin:my-reviewer".into(),
            },
        ),
    ] {
        let (config, settings, warnings) = resolve(
            json!({"repos": {"acme/app": app(json!({"selfReview": value}))}}),
            "acme/app",
        );
        assert_eq!(settings.self_review.named, Some(expected), "{value}");
        assert!(settings.self_review.refused.is_empty(), "{value}");
        assert!(
            !warnings.iter().any(|w| w.contains("selfReview")),
            "{value}: {warnings:?}"
        );
        assert!(config.unwrap().get("selfReview").is_some(), "{value}");
    }
}

#[test]
fn a_self_review_that_says_nothing_leaves_the_default_standing() {
    for value in [json!({}), json!({"skill": "", "agent": null})] {
        let (config, settings, warnings) = resolve(
            json!({"defaults": {"selfReview": {"agent": "my-reviewer"}},
                   "repos": {"acme/app": app(json!({"selfReview": value}))}}),
            "acme/app",
        );
        assert_eq!(
            settings.self_review.named,
            Some(SelfReview::Agent {
                name: "my-reviewer".into()
            }),
            "{value}"
        );
        assert!(
            !warnings.iter().any(|w| w.contains("selfReview")),
            "{value}: {warnings:?}"
        );
        assert_eq!(
            config.unwrap()["selfReview"],
            json!({"agent": "my-reviewer"})
        );
    }
}

#[test]
fn an_unusable_self_review_is_said_and_the_level_below_stands() {
    let long = "a".repeat(129);
    for (value, said) in [
        (json!("my-code-review"), "selfReview is a string"),
        (json!(["my-code-review"]), "selfReview is an array"),
        (
            json!({"skill": "my-code-review", "agent": "my-reviewer"}),
            "has both skill and agent",
        ),
        (json!({"skill": 3}), "selfReview.skill is a number"),
        (json!({"skill": "my review"}), "whitespace or control"),
        (json!({"agent": "my\u{7}reviewer"}), "whitespace or control"),
        (json!({"agent": long}), "longer than 128"),
        (json!({"args": "--no-comment"}), "has no skill"),
    ] {
        let (config, settings, warnings) = resolve(
            json!({"defaults": {"selfReview": {"agent": "my-reviewer"}},
                   "repos": {"acme/app": app(json!({"selfReview": value}))}}),
            "acme/app",
        );
        assert_eq!(
            config.unwrap()["selfReview"],
            json!({"agent": "my-reviewer"}),
            "{value}"
        );
        assert_eq!(settings.self_review.refused.len(), 1, "{value}");
        let line = &settings.self_review.refused[0];
        assert!(line.contains(said), "{value}: {line}");
        assert!(warnings.contains(line), "{value}: {warnings:?}");
    }
}

#[test]
fn unusable_self_review_args_are_dropped_alone() {
    for (value, kept, said) in [
        (
            json!({"skill": "my-code-review", "args": 1}),
            json!({"skill": "my-code-review"}),
            "selfReview.args is a number",
        ),
        (
            json!({"skill": "my-code-review", "args": "a\u{7}b"}),
            json!({"skill": "my-code-review"}),
            "control characters",
        ),
        (
            json!({"agent": "my-reviewer", "args": "--x"}),
            json!({"agent": "my-reviewer"}),
            "goes with skill",
        ),
    ] {
        let (config, settings, warnings) = resolve(
            json!({"repos": {"acme/app": app(json!({"selfReview": value}))}}),
            "acme/app",
        );
        assert_eq!(config.unwrap()["selfReview"], kept, "{value}");
        assert!(
            settings.self_review.refused[0].contains(said),
            "{value}: {:?}",
            settings.self_review.refused
        );
        assert!(warnings.iter().any(|w| w.contains(said)), "{warnings:?}");
    }
}

#[test]
fn an_unknown_self_review_key_is_only_a_warning() {
    let (_, settings, warnings) = resolve(
        json!({"repos": {"acme/app": app(json!({
            "selfReview": {"agent": "my-reviewer", "model": "opus"}
        }))}}),
        "acme/app",
    );
    assert!(settings.self_review.named.is_some());
    assert!(settings.self_review.refused.is_empty());
    assert!(
        warnings.iter().any(|w| w.contains("selfReview.model")),
        "{warnings:?}"
    );
}

#[test]
fn a_repositorys_self_review_replaces_the_default_whole_and_null_clears_it() {
    let defaults = json!({"selfReview": {"skill": "my-code-review", "args": "--x"}});
    let resolved = |entry: Value| {
        let (config, settings, _) = resolve(
            json!({"defaults": defaults, "repos": {"acme/app": app(entry)}}),
            "acme/app",
        );
        (config.unwrap(), settings.self_review.named)
    };
    let (config, named) = resolved(json!({"selfReview": {"agent": "my-reviewer"}}));
    assert_eq!(config["selfReview"], json!({"agent": "my-reviewer"}));
    assert_eq!(
        named,
        Some(SelfReview::Agent {
            name: "my-reviewer".into()
        })
    );
    let (config, named) = resolved(json!({"selfReview": null}));
    assert!(config.get("selfReview").is_none());
    assert_eq!(named, None);
    let (config, _) = resolved(json!({}));
    assert_eq!(config["selfReview"], defaults["selfReview"]);
}

#[test]
fn an_unregistered_repo_has_no_self_review() {
    let (_, settings, _) = resolve(
        json!({"defaults": {"selfReview": {"agent": "my-reviewer"}}, "repos": {}}),
        "acme/app",
    );
    assert_eq!(settings.self_review, SelfReviewSetting::default());
}

#[test]
fn server_port_validates_range_and_shape() {
    let (_, settings, warnings) = resolve(json!({"serverPort": 4578}), "");
    assert_eq!(settings.server_port, Some(4578));
    assert!(warnings.is_empty(), "{warnings:?}");

    let (_, settings, warnings) = resolve(json!({}), "");
    assert_eq!(settings.server_port, None);
    assert!(warnings.is_empty(), "{warnings:?}");

    for bad in [
        json!(0),
        json!(-1),
        json!(70000),
        json!(4578.5),
        json!("4578"),
    ] {
        let (_, settings, warnings) = resolve(json!({"serverPort": bad}), "");
        assert_eq!(settings.server_port, None, "bad={bad}");
        assert!(
            warnings.iter().any(|w| w.contains("serverPort")),
            "bad={bad} warnings={warnings:?}"
        );
    }
}
