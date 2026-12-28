use super::*;
use crate::kernel::config::ReviewEngine;

use crate::task::{NOW, Usage, Window, decide};

#[test]
fn a_cache_stamped_in_the_future_skips_the_check() {
    let usage =
        Usage::Read(json!({ "captured_at": NOW + 1, "five_hour": { "used_percentage": 90.0 } }));
    let (engine, reason) = decide(
        &ReviewEngine::Auto,
        &usage,
        NOW,
        || panic!("PATH was searched although the cache is not trusted"),
        || None,
    )
    .unwrap();
    assert_eq!(engine, Engine::Claude);
    assert_eq!(reason, Reason::CacheFuture { ahead_secs: 1 });
    assert_eq!(reason.code(), "cache-future");

    let text = message(engine, &reason, "auto", false, Path::new("/cache"), NOW);
    assert_eq!(
        text,
        "The usage check was skipped (/cache is stamped less than a minute in the future), so Claude reviews this round"
    );

    let usage =
        Usage::Read(json!({ "captured_at": NOW, "five_hour": { "used_percentage": 90.0 } }));
    let (engine, _) = decide(&ReviewEngine::Auto, &usage, NOW, || true, || None).unwrap();
    assert_eq!(engine, Engine::Codex);
}

#[test]
fn the_message_names_the_window_and_when_it_resets() {
    let cache = Path::new("/cache");
    let w = Window {
        name: "5h",
        used: 62.0,
        resets_at: Some(NOW + 3900),
    };
    let text = message(
        Engine::Codex,
        &Reason::Tripped(w.clone()),
        "auto",
        false,
        cache,
        NOW,
    );
    assert_eq!(
        text,
        "5h is at 62%, so the review switches to codex (resets in 1 h 5 min)"
    );

    let w_no_reset = Window {
        name: "5h",
        used: 62.0,
        resets_at: None,
    };
    let text = message(
        Engine::Codex,
        &Reason::Tripped(w_no_reset),
        "auto",
        false,
        cache,
        NOW,
    );
    assert_eq!(text, "5h is at 62%, so the review switches to codex");

    let text = message(
        Engine::Claude,
        &Reason::CacheStale { age_secs: 900 },
        "auto",
        false,
        cache,
        NOW,
    );
    assert!(text.contains("was skipped"));
    assert!(text.contains("/cache"));
}

#[test]
fn a_missing_cache_says_no_session_reported_either() {
    let text = message(
        Engine::Claude,
        &Reason::CacheMissing,
        "auto",
        false,
        Path::new("/cache"),
        NOW,
    );
    assert_eq!(
        text,
        "The usage check was skipped (no session reported rate limits in the last 15 minutes and /cache does not exist), so Claude reviews this round"
    );
}

#[test]
fn the_message_for_a_codex_that_is_short_too_names_both_windows() {
    let claude = Window {
        name: "5h",
        used: 62.0,
        resets_at: Some(NOW + 600),
    };
    let codex = |resets_at| Window {
        name: "7d",
        used: 80.0,
        resets_at,
    };
    let said = |codex| {
        message(
            Engine::Claude,
            &Reason::CodexTripped {
                claude: claude.clone(),
                codex,
            },
            "auto",
            false,
            Path::new("/cache"),
            NOW,
        )
    };
    assert_eq!(
        said(codex(Some(NOW + 3900))),
        "5h is at 62%, but codex's 7d is at 80% too (resets in 1 h 5 min), so Claude reviews this round"
    );
    assert_eq!(
        said(codex(None)),
        "5h is at 62%, but codex's 7d is at 80% too, so Claude reviews this round"
    );
}

#[test]
fn the_message_for_an_agy_worker_says_agy_uses_its_own_subagent() {
    let cache = Path::new("/cache");
    assert_eq!(
        message(Engine::Agy, &Reason::Pinned, "claude", false, cache, NOW),
        "reviewEngine is claude, so agy reviews this round with a fresh sub-agent"
    );
    assert_eq!(
        message(Engine::Agy, &Reason::OwnAgent, "auto", false, cache, NOW),
        "reviewEngine is auto, so agy reviews this round with a fresh sub-agent (Claude's usage is not checked)"
    );
    assert_eq!(
        message(Engine::Agy, &Reason::Pinned, "agy", true, cache, NOW),
        "reviewEngine is agy, so agy reviews this round"
    );
    assert_eq!(
        message(Engine::Codex, &Reason::Pinned, "codex", false, cache, NOW),
        "reviewEngine is codex, so codex reviews this round"
    );
}

#[test]
fn claude_review_tuning_is_not_returned_for_agy() {
    let mut tunings = crate::kernel::config::ReviewTunings::default();
    tunings.claude.model = Some("sonnet".to_string());
    tunings.claude.reasoning_effort = Some("high".to_string());
    tunings.claude.refused.push("bad value".to_string());
    assert_eq!(
        tunings.for_engine(Engine::Agy.as_str()),
        Some(&ReviewTuning::default())
    );
    assert!(tunings.for_engine(Engine::Claude.as_str()).is_some());
}
