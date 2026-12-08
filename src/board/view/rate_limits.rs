//! The rate limits of each account the agents run under, from the agent session ledger.

use std::path::Path;

use serde::Serialize;

use crate::registry::{AgentSession, RateWindow};
use crate::task::newest_limits;

/// The rate limit windows of the accounts the ledger has a figure for. Every poll carries it,
/// with no `accounts` when no session has said one, and `error` when the ledger could not be
/// listed: not the same as no figure.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RateLimitsState {
    pub accounts: Vec<AccountRateLimits>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One account — an agent and the config directory it runs under — as its newest session with a
/// figure last drew it. `lastEventAt` is when that session was last heard from, which is not
/// when the figures were drawn, so the page judges how old they may be.
///
/// Antigravity keeps one pair of windows for Gemini models and another for third-party models,
/// so an `agy` account makes one entry per `pool` (`gemini` / `thirdParty`); a Claude or Codex
/// account has no `pool`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountRateLimits {
    pub agent: String,
    pub config_dir: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pool: Option<String>,
    pub session_id: String,
    pub last_event_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub five_hour: Option<RateLimitWindow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seven_day: Option<RateLimitWindow>,
}

/// One window of an account: the share used and when it resets, epoch seconds.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RateLimitWindow {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used_percent: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<i64>,
}

fn window(w: &RateWindow) -> RateLimitWindow {
    RateLimitWindow {
        used_percent: w.used_percent,
        resets_at: w.resets_at,
    }
}

/// The agents whose rows carry rate limit windows: Claude Code and Antigravity from their status
/// lines, Codex from its rollout when a turn ends.
const AGENTS: [&str; 3] = ["claude", "codex", "agy"];

/// Whether a pair of windows says anything: some share used, or a reset coming. An Antigravity
/// pool nobody has drawn from since its reset reads 0% with no reset time on every draw, and
/// a row for it would only crowd out the pool in use.
fn drawn_from(windows: [&Option<RateWindow>; 2]) -> bool {
    windows.into_iter().flatten().any(|w| {
        w.used_percent.is_some_and(|used| used > 0.0) || w.resets_at.is_some_and(|at| at > 0)
    })
}

/// The accounts of `rows`, by config directory, each from the row `newest_limits` picks for it,
/// ordered by agent (Claude, Codex, Antigravity), then by directory, then Gemini before
/// third-party models.
pub fn rate_limits_of(rows: Result<Vec<AgentSession>, String>) -> RateLimitsState {
    let rows = match rows {
        Ok(rows) => rows,
        Err(error) => {
            return RateLimitsState {
                accounts: Vec::new(),
                error: Some(error),
            };
        }
    };
    let mut accounts = Vec::new();
    for agent in AGENTS {
        let mut dirs: Vec<&str> = Vec::new();
        for row in &rows {
            let Some(dir) = row.config_dir.as_deref() else {
                continue;
            };
            if row.agent.as_deref() == Some(agent)
                && !dirs.iter().any(|seen| Path::new(dir) == Path::new(seen))
            {
                dirs.push(dir);
            }
        }
        dirs.sort_unstable();
        for dir in dirs {
            let Some((row, last_event_at, limits)) = newest_limits(&rows, agent, Path::new(dir))
            else {
                continue;
            };
            let account =
                |pool: Option<&str>, five: &Option<RateWindow>, seven: &Option<RateWindow>| {
                    AccountRateLimits {
                        agent: agent.to_string(),
                        config_dir: dir.to_string(),
                        pool: pool.map(str::to_string),
                        session_id: row.session_id.clone(),
                        last_event_at,
                        five_hour: five.as_ref().map(window),
                        seven_day: seven.as_ref().map(window),
                    }
                };
            if agent != "agy" {
                accounts.push(account(None, &limits.five_hour, &limits.seven_day));
                continue;
            }
            let pools = [
                ("gemini", &limits.five_hour, &limits.seven_day),
                (
                    "thirdParty",
                    &limits.third_party_five_hour,
                    &limits.third_party_seven_day,
                ),
            ];
            for (pool, five, seven) in pools {
                if drawn_from([five, seven]) {
                    accounts.push(account(Some(pool), five, seven));
                }
            }
        }
    }
    RateLimitsState {
        accounts,
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::RateLimits;

    fn row(
        id: &str,
        agent: &str,
        dir: &str,
        last_event_at: i64,
        five: Option<f64>,
    ) -> AgentSession {
        AgentSession {
            session_id: id.to_string(),
            agent: Some(agent.to_string()),
            config_dir: Some(dir.to_string()),
            last_event_at: Some(last_event_at),
            rate_limits: five.map(|used| RateLimits {
                five_hour: Some(RateWindow {
                    used_percent: Some(used),
                    resets_at: Some(900),
                    ..RateWindow::default()
                }),
                ..RateLimits::default()
            }),
            ..AgentSession::default()
        }
    }

    #[test]
    fn two_sessions_of_one_account_make_one_entry_from_the_newer_row_with_a_figure() {
        let state = rate_limits_of(Ok(vec![
            row("old", "claude", "/cfg/a", 100, Some(10.0)),
            row("new", "claude", "/cfg/a", 200, Some(30.0)),
            // Newest, but it has drawn no figure yet.
            row("bare", "claude", "/cfg/a", 300, None),
        ]));
        assert_eq!(state.error, None);
        assert_eq!(state.accounts.len(), 1);
        let account = &state.accounts[0];
        assert_eq!(
            (account.agent.as_str(), account.session_id.as_str()),
            ("claude", "new")
        );
        assert_eq!(account.config_dir, "/cfg/a");
        assert_eq!(account.last_event_at, 200);
        assert_eq!(
            account.five_hour,
            Some(RateLimitWindow {
                used_percent: Some(30.0),
                resets_at: Some(900)
            })
        );
        assert_eq!(account.seven_day, None);
    }

    #[test]
    fn two_accounts_make_two_entries_ordered_by_directory() {
        let state = rate_limits_of(Ok(vec![
            row("b", "claude", "/cfg/b", 100, Some(1.0)),
            row("a", "claude", "/cfg/a", 100, Some(2.0)),
        ]));
        let dirs: Vec<&str> = state
            .accounts
            .iter()
            .map(|a| a.config_dir.as_str())
            .collect();
        assert_eq!(dirs, ["/cfg/a", "/cfg/b"]);
    }

    #[test]
    fn a_ledger_that_cannot_be_listed_is_an_error_not_an_empty_list() {
        let state = rate_limits_of(Err("agent-sessions: denied".to_string()));
        assert!(state.accounts.is_empty());
        assert_eq!(state.error.as_deref(), Some("agent-sessions: denied"));
        let json = serde_json::to_value(rate_limits_of(Ok(Vec::new()))).unwrap();
        assert_eq!(json, serde_json::json!({"accounts": []}));
    }

    #[test]
    fn a_row_of_another_agent_is_not_an_account() {
        let state = rate_limits_of(Ok(vec![row("x", "other", "/cfg/a", 100, Some(5.0))]));
        assert!(state.accounts.is_empty());
    }

    #[test]
    fn a_codex_account_is_one_entry_without_a_pool_between_claude_and_agy() {
        let codex = AgentSession {
            rate_limits: Some(RateLimits {
                seven_day: used(13.0, Some(9_000)),
                ..RateLimits::default()
            }),
            ..row("x", "codex", "/home/.codex", 100, None)
        };
        let state = rate_limits_of(Ok(vec![
            AgentSession {
                rate_limits: Some(RateLimits {
                    five_hour: used(1.0, Some(800)),
                    ..RateLimits::default()
                }),
                ..row("g", "agy", "/home/.gemini/config", 100, None)
            },
            codex,
            row("c", "claude", "/cfg/z", 100, Some(3.0)),
        ]));
        let agents: Vec<&str> = state.accounts.iter().map(|a| a.agent.as_str()).collect();
        assert_eq!(agents, ["claude", "codex", "agy"]);
        let account = &state.accounts[1];
        assert_eq!(account.pool, None);
        assert_eq!(account.config_dir, "/home/.codex");
        assert_eq!(account.five_hour, None);
        assert_eq!(
            account.seven_day,
            Some(RateLimitWindow {
                used_percent: Some(13.0),
                resets_at: Some(9_000)
            })
        );
    }

    fn agy_row(id: &str, dir: &str, at: i64, limits: RateLimits) -> AgentSession {
        AgentSession {
            rate_limits: Some(limits),
            ..row(id, "agy", dir, at, None)
        }
    }

    fn used(percent: f64, resets_at: Option<i64>) -> Option<RateWindow> {
        Some(RateWindow {
            used_percent: Some(percent),
            resets_at,
            ..RateWindow::default()
        })
    }

    #[test]
    fn an_agy_account_makes_one_entry_per_pool_it_has_drawn_from_after_claude() {
        let state = rate_limits_of(Ok(vec![
            agy_row(
                "g",
                "/home/.gemini/config",
                100,
                RateLimits {
                    five_hour: used(66.0, Some(900)),
                    seven_day: used(41.0, Some(9_000)),
                    third_party_five_hour: used(12.0, Some(800)),
                    third_party_seven_day: used(0.0, None),
                    ..RateLimits::default()
                },
            ),
            row("c", "claude", "/cfg/z", 100, Some(3.0)),
        ]));
        let entries: Vec<(&str, Option<&str>)> = state
            .accounts
            .iter()
            .map(|a| (a.agent.as_str(), a.pool.as_deref()))
            .collect();
        assert_eq!(
            entries,
            [
                ("claude", None),
                ("agy", Some("gemini")),
                ("agy", Some("thirdParty"))
            ]
        );
        let third = &state.accounts[2];
        assert_eq!(third.session_id, "g");
        assert_eq!(
            third.five_hour,
            Some(RateLimitWindow {
                used_percent: Some(12.0),
                resets_at: Some(800)
            })
        );
        assert_eq!(
            third.seven_day,
            Some(RateLimitWindow {
                used_percent: Some(0.0),
                resets_at: None
            })
        );
        let json = serde_json::to_value(&state.accounts[1]).unwrap();
        assert_eq!(json["pool"], "gemini");
        assert!(
            serde_json::to_value(&state.accounts[0])
                .unwrap()
                .get("pool")
                .is_none()
        );
    }

    #[test]
    fn an_agy_pool_nobody_has_drawn_from_since_its_reset_has_no_entry() {
        let state = rate_limits_of(Ok(vec![agy_row(
            "g",
            "/home/.gemini/config",
            100,
            RateLimits {
                five_hour: used(0.0, None),
                seven_day: used(0.0, None),
                third_party_five_hour: used(0.0, None),
                third_party_seven_day: used(0.0, None),
                ..RateLimits::default()
            },
        )]));
        assert!(state.accounts.is_empty());
    }
}
