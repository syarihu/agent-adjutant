use super::*;
use crate::kernel::config::ReviewEngine;
use crate::registry::{AgentSession, RateLimits};

use serde_json::json;

pub(crate) const NOW: i64 = 1_800_000_000;

#[test]
fn a_pinned_engine_does_not_read_the_cache() {
    let (engine, reason) = decide(
        &ReviewEngine::Claude,
        &Usage::Missing,
        NOW,
        || panic!("PATH was searched although nothing tripped"),
        || panic!("codex's usage was read for a pinned engine"),
    )
    .unwrap();
    assert_eq!(engine, Engine::Claude);
    assert_eq!(reason, Reason::Pinned);

    let (engine, reason) = decide(
        &ReviewEngine::Codex,
        &Usage::Missing,
        NOW,
        || panic!("PATH was searched although nothing tripped"),
        || panic!("codex's usage was read for a pinned engine"),
    )
    .unwrap();
    assert_eq!(engine, Engine::Codex);
    assert_eq!(reason, Reason::Pinned);
}

#[test]
fn an_unknown_setting_is_an_error() {
    let err = decide(
        &ReviewEngine::Other("\"sometimes\"".into()),
        &Usage::Missing,
        NOW,
        || false,
        || None,
    )
    .unwrap_err();
    assert_eq!(
        err,
        "reviewEngine is \"sometimes\"; it takes \"auto\", \"claude\" or \"codex\""
    );
}

#[test]
fn five_hour_trips_at_fifty() {
    let usage = Usage::Read(json!({
        "captured_at": NOW,
        "five_hour": { "used_percentage": 50.0 }
    }));
    let (engine, reason) = decide(&ReviewEngine::Auto, &usage, NOW, || true, || None).unwrap();
    assert_eq!(engine, Engine::Codex);
    assert_eq!(
        reason,
        Reason::Tripped(Window {
            name: "5h",
            used: 50.0,
            resets_at: None
        })
    );

    let usage = Usage::Read(json!({
        "captured_at": NOW,
        "five_hour": { "used_percentage": 49.9 }
    }));
    let (engine, reason) = decide(
        &ReviewEngine::Auto,
        &usage,
        NOW,
        || panic!("PATH was searched although nothing tripped"),
        || None,
    )
    .unwrap();
    assert_eq!(engine, Engine::Claude);
    assert_eq!(
        reason,
        Reason::WithinLimits {
            five_hour: Some(49.9),
            seven_day: None
        }
    );
}

#[test]
fn seven_day_trips_only_above_seventy() {
    let usage = Usage::Read(json!({
        "captured_at": NOW,
        "seven_day": { "used_percentage": 70.0 }
    }));
    let (engine, reason) = decide(
        &ReviewEngine::Auto,
        &usage,
        NOW,
        || panic!("PATH was searched although nothing tripped"),
        || None,
    )
    .unwrap();
    assert_eq!(engine, Engine::Claude);
    assert_eq!(
        reason,
        Reason::WithinLimits {
            five_hour: None,
            seven_day: Some(70.0)
        }
    );

    let usage = Usage::Read(json!({
        "captured_at": NOW,
        "seven_day": { "used_percentage": 70.1 }
    }));
    let (engine, reason) = decide(&ReviewEngine::Auto, &usage, NOW, || true, || None).unwrap();
    assert_eq!(engine, Engine::Codex);
    assert_eq!(
        reason,
        Reason::Tripped(Window {
            name: "7d",
            used: 70.1,
            resets_at: None
        })
    );
}

#[test]
fn when_both_trip_the_five_hour_window_is_named_with_its_own_reset() {
    let usage = Usage::Read(json!({
        "captured_at": NOW,
        "five_hour": { "used_percentage": 60.0, "resets_at": 100 },
        "seven_day": { "used_percentage": 90.0, "resets_at": 200 }
    }));
    let (_, reason) = decide(&ReviewEngine::Auto, &usage, NOW, || true, || None).unwrap();
    assert_eq!(
        reason,
        Reason::Tripped(Window {
            name: "5h",
            used: 60.0,
            resets_at: Some(100)
        })
    );
}

#[test]
fn each_window_is_judged_on_its_own() {
    let usage = Usage::Read(json!({
        "captured_at": NOW,
        "seven_day": { "used_percentage": 80.0 }
    }));
    let (_, reason) = decide(&ReviewEngine::Auto, &usage, NOW, || true, || None).unwrap();
    assert_eq!(
        reason,
        Reason::Tripped(Window {
            name: "7d",
            used: 80.0,
            resets_at: None
        })
    );

    let usage = Usage::Read(json!({
        "captured_at": NOW,
        "five_hour": { "used_percentage": 10.0 }
    }));
    let (_, reason) = decide(&ReviewEngine::Auto, &usage, NOW, || false, || None).unwrap();
    assert_eq!(
        reason,
        Reason::WithinLimits {
            five_hour: Some(10.0),
            seven_day: None
        }
    );
}

#[test]
fn a_cache_with_neither_window_skips_the_check() {
    let usage = Usage::Read(json!({ "captured_at": NOW }));
    let (engine, reason) = decide(
        &ReviewEngine::Auto,
        &usage,
        NOW,
        || panic!("PATH was searched although nothing tripped"),
        || None,
    )
    .unwrap();
    assert_eq!(engine, Engine::Claude);
    assert_eq!(reason, Reason::NoUsage);
}

#[test]
fn a_cache_older_than_fifteen_minutes_skips_the_check() {
    let usage =
        Usage::Read(json!({ "captured_at": NOW - 901, "five_hour": { "used_percentage": 90.0 } }));
    let (_, reason) = decide(&ReviewEngine::Auto, &usage, NOW, || false, || None).unwrap();
    assert_eq!(reason, Reason::CacheStale { age_secs: 901 });

    let usage =
        Usage::Read(json!({ "captured_at": NOW - 900, "five_hour": { "used_percentage": 90.0 } }));
    let (_, reason) = decide(&ReviewEngine::Auto, &usage, NOW, || true, || None).unwrap();
    assert_eq!(
        reason,
        Reason::Tripped(Window {
            name: "5h",
            used: 90.0,
            resets_at: None
        })
    );
}

#[test]
fn a_cache_without_captured_at_or_not_an_object_is_broken() {
    let usage = Usage::Read(json!({ "five_hour": { "used_percentage": 90.0 } }));
    let (_, reason) = decide(&ReviewEngine::Auto, &usage, NOW, || false, || None).unwrap();
    assert_eq!(reason, Reason::CacheBroken);

    let usage = Usage::Read(json!([1, 2]));
    let (_, reason) = decide(&ReviewEngine::Auto, &usage, NOW, || false, || None).unwrap();
    assert_eq!(reason, Reason::CacheBroken);
}

#[test]
fn a_tripped_window_without_codex_stays_with_claude() {
    let usage =
        Usage::Read(json!({ "captured_at": NOW, "five_hour": { "used_percentage": 62.0 } }));
    let (engine, reason) = decide(&ReviewEngine::Auto, &usage, NOW, || false, || None).unwrap();
    assert_eq!(engine, Engine::Claude);
    assert_eq!(
        reason,
        Reason::CodexMissing(Window {
            name: "5h",
            used: 62.0,
            resets_at: None
        })
    );
}

#[test]
fn the_cache_is_read_as_missing_broken_or_read() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("missing.json");
    assert!(matches!(read_cache(&path), Usage::Missing));

    let path = tmp.path().join("broken.json");
    std::fs::write(&path, "not json").unwrap();
    assert!(matches!(read_cache(&path), Usage::Broken));

    let path = tmp.path().join("valid.json");
    std::fs::write(&path, r#"{"captured_at": 1}"#).unwrap();
    assert!(matches!(read_cache(&path), Usage::Read(_)));
}

#[test]
fn the_cache_sits_directly_under_the_config_dir() {
    assert_eq!(
        cache_path(Path::new("/cfg/a")),
        PathBuf::from("/cfg/a/rate-limit-cache.json")
    );
}

fn window(used: Option<f64>, resets_at: Option<i64>) -> RateWindow {
    RateWindow {
        used_percent: used,
        resets_at,
        ..Default::default()
    }
}

fn row(
    id: &str,
    agent: &str,
    config_dir: &str,
    last_event_at: i64,
    five: Option<RateWindow>,
    seven: Option<RateWindow>,
) -> AgentSession {
    AgentSession {
        session_id: id.to_string(),
        agent: Some(agent.to_string()),
        config_dir: Some(config_dir.to_string()),
        last_event_at: Some(last_event_at),
        rate_limits: Some(RateLimits {
            five_hour: five,
            seven_day: seven,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn claude_row(id: &str, last_event_at: i64, used: f64) -> AgentSession {
    row(
        id,
        "claude",
        "/cfg/a",
        last_event_at,
        Some(window(Some(used), None)),
        None,
    )
}

#[test]
fn the_newest_qualifying_row_of_the_account_is_picked() {
    let dir = Path::new("/cfg/a");
    let mut no_limits = claude_row("no-limits", NOW - 1, 1.0);
    no_limits.rate_limits = None;
    let rows = vec![
        no_limits,
        row(
            "other-dir",
            "claude",
            "/cfg/b",
            NOW - 2,
            Some(window(Some(1.0), None)),
            None,
        ),
        row(
            "codex",
            "codex",
            "/cfg/a",
            NOW - 3,
            Some(window(Some(1.0), None)),
            None,
        ),
        row(
            "no-percent",
            "claude",
            "/cfg/a",
            NOW - 4,
            Some(window(None, Some(NOW))),
            None,
        ),
        claude_row("older", NOW - 600, 20.0),
        claude_row("oldest", NOW - 700, 30.0),
    ];
    let got = ledger_usage(&rows, dir, NOW).unwrap();
    assert_eq!(got.session_id, "older");
    assert_eq!(got.last_event_at, NOW - 600);

    // Not relying on the order the rows come in.
    let rows = vec![
        claude_row("oldest", NOW - 700, 30.0),
        claude_row("newer", NOW - 10, 40.0),
    ];
    assert_eq!(ledger_usage(&rows, dir, NOW).unwrap().session_id, "newer");

    assert_eq!(ledger_usage(&[], dir, NOW), None);
}

#[test]
fn a_config_dir_with_a_trailing_slash_is_the_same_account() {
    let rows = vec![row(
        "s",
        "claude",
        "/cfg/a/",
        NOW,
        Some(window(Some(10.0), None)),
        None,
    )];
    assert!(ledger_usage(&rows, Path::new("/cfg/a"), NOW).is_some());
}

#[test]
fn a_row_is_fresh_for_fifteen_minutes() {
    let dir = Path::new("/cfg/a");
    let at = |last| vec![claude_row("s", last, 10.0)];
    assert!(ledger_usage(&at(NOW - 900), dir, NOW).is_some());
    assert_eq!(ledger_usage(&at(NOW - 901), dir, NOW), None);
    assert_eq!(ledger_usage(&at(NOW + 1), dir, NOW), None);
}

#[test]
fn the_newest_usage_is_returned_whatever_its_age() {
    let dir = Path::new("/cfg/a");
    let rows = vec![claude_row("old", NOW - 1200, 10.0)];
    assert_eq!(newest_usage(&rows, dir).unwrap().session_id, "old");
    assert_eq!(ledger_usage(&rows, dir, NOW), None);
}

fn ledger(five: Option<RateWindow>, seven: Option<RateWindow>) -> Usage {
    Usage::Ledger(LedgerUsage {
        session_id: "s".to_string(),
        last_event_at: NOW,
        five_hour: five,
        seven_day: seven,
    })
}

#[test]
fn ledger_figures_trip_by_the_same_rules_as_the_cache() {
    let usage = ledger(
        Some(window(Some(50.0), Some(NOW + 60))),
        Some(window(Some(10.0), None)),
    );
    let (engine, reason) = decide(&ReviewEngine::Auto, &usage, NOW, || true, || None).unwrap();
    assert_eq!(engine, Engine::Codex);
    assert_eq!(
        reason,
        Reason::Tripped(Window {
            name: "5h",
            used: 50.0,
            resets_at: Some(NOW + 60)
        })
    );

    let usage = ledger(None, Some(window(Some(71.0), Some(NOW + 5))));
    let (engine, reason) = decide(&ReviewEngine::Auto, &usage, NOW, || true, || None).unwrap();
    assert_eq!(engine, Engine::Codex);
    assert_eq!(
        reason,
        Reason::Tripped(Window {
            name: "7d",
            used: 71.0,
            resets_at: Some(NOW + 5)
        })
    );

    let usage = ledger(Some(window(Some(10.0), None)), None);
    let (engine, reason) = decide(
        &ReviewEngine::Auto,
        &usage,
        NOW,
        || panic!("PATH was searched although nothing tripped"),
        || None,
    )
    .unwrap();
    assert_eq!(engine, Engine::Claude);
    assert_eq!(
        reason,
        Reason::WithinLimits {
            five_hour: Some(10.0),
            seven_day: None
        }
    );

    let usage = ledger(Some(window(Some(60.0), None)), None);
    let (engine, reason) = decide(&ReviewEngine::Auto, &usage, NOW, || false, || None).unwrap();
    assert_eq!(engine, Engine::Claude);
    assert_eq!(reason.code(), "codex-missing");

    let (engine, reason) = decide(
        &ReviewEngine::Claude,
        &usage,
        NOW,
        || panic!("PATH was searched although the engine is pinned"),
        || None,
    )
    .unwrap();
    assert_eq!(engine, Engine::Claude);
    assert_eq!(reason, Reason::Pinned);
}

fn codex_limits(
    five: Option<(f64, Option<i64>)>,
    seven: Option<(f64, Option<i64>)>,
) -> CodexLimits {
    let window = |w: Option<(f64, Option<i64>)>| {
        w.map(|(used, resets_at)| RateWindow {
            used_percent: Some(used),
            resets_at,
            ..RateWindow::default()
        })
    };
    CodexLimits {
        five_hour: window(five),
        seven_day: window(seven),
    }
}

/// Claude's 5-hour window at 62%, past the limit, as the cache says it.
fn claude_short() -> Usage {
    Usage::Read(json!({
        "captured_at": NOW,
        "five_hour": { "used_percentage": 62.0, "resets_at": NOW + 600 }
    }))
}

#[test]
fn codex_usage_is_not_read_when_nothing_trips_or_codex_is_missing() {
    let usage = Usage::Read(json!({
        "captured_at": NOW,
        "five_hour": { "used_percentage": 10.0 }
    }));
    let (engine, _) = decide(
        &ReviewEngine::Auto,
        &usage,
        NOW,
        || panic!("PATH was searched although nothing tripped"),
        || panic!("codex's usage was read although nothing tripped"),
    )
    .unwrap();
    assert_eq!(engine, Engine::Claude);

    let (engine, reason) = decide(
        &ReviewEngine::Auto,
        &claude_short(),
        NOW,
        || false,
        || panic!("codex's usage was read although codex is not on PATH"),
    )
    .unwrap();
    assert_eq!(engine, Engine::Claude);
    assert_eq!(reason.code(), "codex-missing");
}

#[test]
fn a_codex_window_that_trips_keeps_the_review_on_claude() {
    let claude = Window {
        name: "5h",
        used: 62.0,
        resets_at: Some(NOW + 600),
    };
    let tripped = |limits: CodexLimits| {
        decide(
            &ReviewEngine::Auto,
            &claude_short(),
            NOW,
            || true,
            || Some(limits),
        )
        .unwrap()
    };

    let (engine, reason) = tripped(codex_limits(None, Some((80.0, Some(NOW + 86_400)))));
    assert_eq!(engine, Engine::Claude);
    assert_eq!(
        reason,
        Reason::CodexTripped {
            claude: claude.clone(),
            codex: Window {
                name: "7d",
                used: 80.0,
                resets_at: Some(NOW + 86_400)
            }
        }
    );
    assert_eq!(reason.code(), "codex-tripped");

    // The same thresholds as Claude's, the 5-hour window first.
    let (_, reason) = tripped(codex_limits(
        Some((50.0, Some(NOW + 60))),
        Some((90.0, Some(NOW + 86_400))),
    ));
    assert!(matches!(
        reason,
        Reason::CodexTripped {
            codex: Window { name: "5h", .. },
            ..
        }
    ));
    let (engine, reason) = tripped(codex_limits(
        Some((49.9, Some(NOW + 60))),
        Some((70.0, Some(NOW + 86_400))),
    ));
    assert_eq!(engine, Engine::Codex);
    assert_eq!(reason, Reason::Tripped(claude));
}

#[test]
fn a_codex_window_that_is_over_or_has_no_reset_time_counts_for_nothing() {
    for limits in [
        codex_limits(Some((99.0, Some(NOW))), None),
        codex_limits(Some((99.0, Some(NOW - 5))), Some((99.0, None))),
        codex_limits(None, None),
    ] {
        let (engine, reason) = decide(
            &ReviewEngine::Auto,
            &claude_short(),
            NOW,
            || true,
            || Some(limits),
        )
        .unwrap();
        assert_eq!(engine, Engine::Codex);
        assert_eq!(reason.code(), "tripped");
    }
}

#[test]
fn codex_whose_usage_is_unknown_is_taken_as_before() {
    let (engine, reason) =
        decide(&ReviewEngine::Auto, &claude_short(), NOW, || true, || None).unwrap();
    assert_eq!(engine, Engine::Codex);
    assert_eq!(reason.code(), "tripped");
}

#[test]
fn the_ledger_path_asks_codex_too() {
    let usage = ledger(Some(window(Some(55.0), Some(NOW + 60))), None);
    let (engine, reason) = decide(
        &ReviewEngine::Auto,
        &usage,
        NOW,
        || true,
        || Some(codex_limits(Some((51.0, Some(NOW + 30))), None)),
    )
    .unwrap();
    assert_eq!(engine, Engine::Claude);
    assert_eq!(reason.code(), "codex-tripped");
}

#[test]
fn an_agy_worker_uses_its_own_subagent_unless_codex_is_pinned() {
    let hot_usage = Usage::Read(json!({
        "captured_at": NOW,
        "five_hour": { "used_percentage": 95.0 }
    }));

    let (engine, reason) = decide_for(
        &ReviewEngine::Auto,
        Agent::Agy,
        &hot_usage,
        NOW,
        || panic!("codex PATH check should not run for an agy worker under auto"),
        || panic!("codex usage check should not run for an agy worker under auto"),
    )
    .unwrap();
    assert_eq!(engine, Engine::Agy);
    assert_eq!(engine.as_str(), "agy");
    assert_eq!(engine.display_name(), "agy");
    assert_eq!(reason, Reason::OwnAgent);
    assert_eq!(reason.code(), "own-agent");

    let (engine, reason) = decide_for(
        &ReviewEngine::Claude,
        Agent::Agy,
        &hot_usage,
        NOW,
        || panic!("codex PATH check should not run when claude is pinned on agy"),
        || panic!("codex usage check should not run when claude is pinned on agy"),
    )
    .unwrap();
    assert_eq!(engine, Engine::Agy);
    assert_eq!(reason, Reason::Pinned);

    let (engine, reason) = decide_for(
        &ReviewEngine::Codex,
        Agent::Agy,
        &hot_usage,
        NOW,
        || panic!("codex PATH check should not run when codex is pinned"),
        || panic!("codex usage check should not run when codex is pinned"),
    )
    .unwrap();
    assert_eq!(engine, Engine::Codex);
    assert_eq!(reason, Reason::Pinned);

    let err = decide_for(
        &ReviewEngine::Other("\"sometimes\"".into()),
        Agent::Agy,
        &Usage::Missing,
        NOW,
        || false,
        || None,
    )
    .unwrap_err();
    assert_eq!(
        err,
        "reviewEngine is \"sometimes\"; it takes \"auto\", \"claude\" or \"codex\""
    );
}

mod chosen {
    use super::*;
    use crate::kernel::agents::{AgentDef, CLAUDE_REVIEW_RUNNER, builtin_agents};
    use std::collections::BTreeMap;

    /// The built-ins, an added reader, and `written` as the review commands the person wrote.
    fn agents(written: &[(&str, &str)]) -> BTreeMap<String, AgentDef> {
        let mut agents = builtin_agents();
        let mut reader = agents["codex"].clone();
        reader.self_review_runner = Some("reader -r".to_string());
        agents.insert("reader".to_string(), reader);
        for (name, template) in written {
            agents.get_mut(*name).unwrap().self_review_runner = Some(template.to_string());
        }
        agents
    }

    /// The engine and the command's template of one round, with the usage check skipped.
    fn picked(
        reviewer: Reviewer<'_>,
        worker: Option<&str>,
        written: &[(&str, &str)],
    ) -> (String, Option<String>) {
        let agents = agents(written);
        let pick = decide_chosen(
            reviewer,
            worker,
            &agents,
            &Usage::Missing,
            NOW,
            || false,
            || None,
        )
        .unwrap();
        let command = pick.command.map(|line| {
            assert_eq!(line.built_in, line.template == CLAUDE_REVIEW_RUNNER);
            line.template.to_string()
        });
        (pick.engine, command)
    }

    const WORKERS: [Option<&str>; 4] = [Some("claude"), Some("agy"), Some("codex"), None];

    #[test]
    fn every_value_and_worker_comes_to_an_engine_and_a_command_or_none() {
        let built_in = Some(CLAUDE_REVIEW_RUNNER);
        for (value, expected) in [
            (
                "auto",
                [
                    ("claude", None),
                    ("agy", None),
                    ("claude", built_in),
                    ("claude", built_in),
                ],
            ),
            (
                "claude",
                [
                    ("claude", None),
                    ("claude", built_in),
                    ("claude", built_in),
                    ("claude", built_in),
                ],
            ),
            ("codex", [("codex", None); 4]),
            ("reader", [("reader", Some("reader -r")); 4]),
        ] {
            for (worker, (engine, command)) in WORKERS.into_iter().zip(expected) {
                assert_eq!(
                    picked(Reviewer::Chosen(value), worker, &[]),
                    (engine.to_string(), command.map(str::to_string)),
                    "{value} / {worker:?}"
                );
            }
        }
    }

    #[test]
    fn a_command_the_person_wrote_is_used_for_its_name_on_every_worker() {
        let written = [
            ("claude", "my-claude"),
            ("codex", "my-codex"),
            ("agy", "my-agy"),
        ];
        for worker in [Some("claude"), Some("codex"), None] {
            for (value, engine) in [
                ("auto", "claude"),
                ("claude", "claude"),
                ("codex", "codex"),
                ("agy", "agy"),
            ] {
                assert_eq!(
                    picked(Reviewer::Chosen(value), worker, &written),
                    (engine.to_string(), Some(format!("my-{engine}"))),
                    "{value} / {worker:?}"
                );
            }
        }
        // An agy worker under `auto` keeps its own sub-agent; named, agy runs the command.
        assert_eq!(
            picked(Reviewer::Chosen("auto"), Some("agy"), &written),
            ("agy".to_string(), None)
        );
        assert_eq!(
            picked(Reviewer::Chosen("agy"), Some("agy"), &written),
            ("agy".to_string(), Some("my-agy".to_string()))
        );
    }

    #[test]
    fn an_engine_auto_switched_to_is_run_by_the_command_written_for_it() {
        let agents = agents(&[("codex", "my-codex")]);
        let usage = Usage::Read(serde_json::json!({
            "captured_at": NOW, "five_hour": {"used_percentage": 90.0}
        }));
        let pick = decide_chosen(
            Reviewer::Chosen("auto"),
            Some("claude"),
            &agents,
            &usage,
            NOW,
            || true,
            || None,
        )
        .unwrap();
        assert_eq!(pick.engine, "codex");
        assert_eq!(pick.command.unwrap().template, "my-codex");
    }

    #[test]
    fn under_review_engine_an_agy_worker_keeps_its_own_sub_agent() {
        let written = [("claude", "my-claude"), ("agy", "my-agy")];
        for setting in [ReviewEngine::Auto, ReviewEngine::Claude] {
            assert_eq!(
                picked(Reviewer::Setting(&setting), Some("agy"), &written),
                ("agy".to_string(), None)
            );
        }
        assert_eq!(
            picked(Reviewer::Setting(&ReviewEngine::Claude), Some("codex"), &[]),
            ("claude".to_string(), Some(CLAUDE_REVIEW_RUNNER.to_string()))
        );
        let agents = agents(&[]);
        let refused = decide_chosen(
            Reviewer::Setting(&ReviewEngine::Other("\"x\"".to_string())),
            Some("claude"),
            &agents,
            &Usage::Missing,
            NOW,
            || false,
            || None,
        );
        assert!(refused.unwrap_err().starts_with("reviewEngine is"));
    }
}
