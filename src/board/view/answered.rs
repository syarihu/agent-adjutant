//! The gates a person answered lately, read when the TODO opens its 「回答済み」 section.

use crate::board::Server;
use crate::gate;
use crate::infra::clock::{now_secs, utc_stamp};

/// How many days back `/api/gates/answered` reads when the page does not say.
pub const ANSWERED_DAYS_DEFAULT: u32 = 7;
/// The most days it reads, however many are asked for: the archive only grows.
pub const ANSWERED_DAYS_MAX: u32 = 30;
/// The most gates it sends.
pub const ANSWERED_LIMIT: usize = 50;

/// The gates answered in the last `days` days (`/api/gates/answered`), newest answer first.
///
/// Asked for by the page when the section is opened, not joined into `/api/state`, for the reason
/// `task_history` is not: the answered shelf only grows. A quick confirmation is left out; it
/// carries nothing to read, so there is nothing to look back at. A gate closed without a person's
/// answer (`closed`, as moot or by the worker) is left out too; one answered in the terminal is kept.
///
/// An answered shelf that exists and cannot be listed is an error, not an empty list: the page
/// would otherwise say nothing was answered. A single file that cannot be parsed is skipped, as
/// `gate::list` skips it.
pub fn answered_gates(server: &Server, days: u32) -> Result<Vec<gate::Gate>, String> {
    Ok(recently_answered(
        gate::list_checked_shelf(
            &server.ctx.state,
            &server.ctx.repo.slug,
            gate::Shelf::Answered,
        )?,
        now_secs(),
        days,
    ))
}

/// `answered` narrowed to the ones that are not quick and were answered at or after `days` days
/// before `now` (epoch seconds), newest answer first, at most `ANSWERED_LIMIT`. `answeredAt` is a
/// UTC stamp, which sorts as the time does; a gate with none, or with one that is not a stamp, is
/// not placed in time and is left out rather than guessed at.
pub fn recently_answered(answered: Vec<gate::Gate>, now: i64, days: u32) -> Vec<gate::Gate> {
    let since = utc_stamp(now.saturating_sub(i64::from(days) * 86_400));
    let mut kept: Vec<(String, gate::Gate)> = answered
        .into_iter()
        .filter(|g| !g.quick && g.decision.as_deref() != Some(gate::CLOSED))
        .filter_map(|g| {
            let at = g.answered_at.clone().filter(|at| is_stamp(at))?;
            (at >= since).then_some((at, g))
        })
        .collect();
    kept.sort_by(|(a, ga), (b, gb)| b.cmp(a).then_with(|| ga.id.cmp(&gb.id)));
    kept.into_iter()
        .take(ANSWERED_LIMIT)
        .map(|(_, g)| g)
        .collect()
}

/// `YYYYMMDDTHHMMSSZ`, the shape `utc_stamp` writes.
fn is_stamp(at: &str) -> bool {
    let b = at.as_bytes();
    b.len() == 16
        && b[8] == b'T'
        && b[15] == b'Z'
        && b[..8].iter().chain(&b[9..15]).all(u8::is_ascii_digit)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    // 2026-09-22T00:00:00Z
    const NOW: i64 = 1_790_035_200;

    fn answered(id: &str, at: Option<&str>, quick: bool) -> gate::Gate {
        let mut g = json!({
            "id": id,
            "kind": "plan",
            "worktree": "/tmp/wt",
            "title": id,
            "openedAt": "20260901T000000Z",
            "quick": quick,
        });
        if let Some(at) = at {
            g["answeredAt"] = json!(at);
        }
        serde_json::from_value(g).unwrap()
    }

    fn ids(gates: &[gate::Gate]) -> Vec<&str> {
        gates.iter().map(|g| g.id.as_str()).collect()
    }

    #[test]
    fn the_window_is_counted_back_from_now() {
        assert_eq!(utc_stamp(NOW), "20260922T000000Z");
        let list = vec![
            answered("old", Some("20260914T235959Z"), false),
            answered("edge", Some("20260915T000000Z"), false),
            answered("new", Some("20260921T120000Z"), false),
        ];
        assert_eq!(ids(&recently_answered(list, NOW, 7)), ["new", "edge"]);
    }

    #[test]
    fn a_gate_closed_without_an_answer_is_left_out_and_one_answered_in_the_terminal_is_kept() {
        let with = |id: &str, decision: &str| {
            let mut g = answered(id, Some("20260921T000000Z"), false);
            g.decision = Some(decision.to_string());
            g
        };
        let list = vec![
            with("closed", gate::CLOSED),
            with("terminal", gate::TERMINAL),
            with("approve", "approve"),
        ];
        assert_eq!(
            ids(&recently_answered(list, NOW, 7)),
            ["approve", "terminal"]
        );
    }

    #[test]
    fn newest_answer_first_and_ties_by_id() {
        let list = vec![
            answered("b", Some("20260920T000000Z"), false),
            answered("c", Some("20260921T000000Z"), false),
            answered("a", Some("20260920T000000Z"), false),
        ];
        assert_eq!(ids(&recently_answered(list, NOW, 7)), ["c", "a", "b"]);
    }

    #[test]
    fn a_quick_gate_and_one_with_no_usable_time_are_left_out() {
        let list = vec![
            answered("quick", Some("20260921T000000Z"), true),
            answered("none", None, false),
            answered("bad", Some("yesterday"), false),
            answered("short", Some("2026092T000000Z"), false),
            answered("ok", Some("20260921T000000Z"), false),
        ];
        assert_eq!(ids(&recently_answered(list, NOW, 7)), ["ok"]);
    }

    #[test]
    fn no_more_than_the_limit_are_sent_and_they_are_the_newest() {
        let list: Vec<_> = (0..ANSWERED_LIMIT + 5)
            .map(|i| {
                answered(
                    &format!("g{i:03}"),
                    Some(&format!("20260921T0000{:02}Z", i % 60)),
                    false,
                )
            })
            .collect();
        let kept = recently_answered(list, NOW, 7);
        assert_eq!(kept.len(), ANSWERED_LIMIT);
        let times: Vec<_> = kept.iter().filter_map(|g| g.answered_at.clone()).collect();
        assert!(times.windows(2).all(|w| w[0] >= w[1]));
    }
}
