use serde_json::{Value, json};

use super::{string_key, text_param};
use crate::others::{ReadStage, State};

pub(super) fn definition() -> Value {
    json!({
        "name": "adjutant_reviews",
        "description": "The code reviews the person is asked to do: what 「レビュー」 lists, the pull requests of other people that wait on the person's review, and the ones a watch of this machine received for the person to look at (`received` is set: `waiting` is that they have not looked at the newest commit, and nobody asked them for a review). Not the review handling of the person's own task PRs: those are in adjutant_work. Per PR: `id` (owner/repo#N), `repo`, `title`, `url`, `author`, `state`, `rerequest` (asked again after a review), `requestedAt`, `events` (when each thing happened), and `ai`, where the 下読み stands (`stage` none, queued, running, hung, ready, stale or failed, with `counts` when read). `lastSync` is the last sync with GitHub (it runs only when the person asks): when it never ran (`lastSync` null, or its `at` empty), did not finish (`complete` false, `failed`), was cut short (`truncated`) or failed (`error`), or left owners out (those in `skipped` and not in `owners`, whose requests may be missing), the list may be missing requests, so say so instead of saying there are none, and say how long ago the last sync was (from `now` and `lastSync.at`). Read only; it marks nothing as seen. It needs the resident server running (`adj server start`).",
        "inputSchema": {
            "type": "object",
            "properties": {
                "repo": { "type": "string", "description": "owner/name. Leave it out for every repository; with it, only that repository's requests are returned." },
            },
        },
    })
}

pub(in crate::transport::mcp) fn call(args: &Value) -> Result<Value, String> {
    // A `repo` that is not a string would otherwise narrow nothing and return every repository.
    string_key(args, "repo")?;
    let root = crate::registry::state_root(None);
    let doc = crate::board::ask_resident(&root, "/api/others")?;
    reviews_of(&doc, text_param(args, "repo"))
}

/// Where the AI 下読み of a record stands, in the words of the page's stages plus the two it keeps apart.
fn ai_of(rec: &Value, now: Option<i64>) -> Value {
    let Some(ai) = rec.get("ai").filter(|a| a.is_object()) else {
        return json!({ "stage": "none" });
    };
    let stage = ReadStage::of(
        ai["status"].as_str().unwrap_or(""),
        ai["stale"].as_bool() == Some(true),
        ai["launchedAt"].as_str(),
        now,
    );
    let mut out = json!({ "stage": stage.as_str() });
    for key in ["counts", "sha", "launchedAt", "finishedAt", "mode", "error"] {
        if !ai[key].is_null() {
            out[key] = ai[key].clone();
        }
    }
    out
}

/// What the list of the resident (`GET /api/others`) holds for the person to review: the records that wait on them (not those
/// waiting on the author, nor done), whose own-task PRs are only there when someone also requested them of the person, as the list
/// has it. `repo` narrows by repository ignoring case.
fn reviews_of(doc: &Value, repo: Option<&str>) -> Result<Value, String> {
    // A document with no list is not a list with nothing in it.
    let records = doc["records"]
        .as_array()
        .ok_or("the resident's answer has no list of records")?;
    let now = doc["now"].as_i64();
    // Not `unwrap_or_default`: the default state is `Requested`, which would list a record with no
    // readable state.
    let state = |r: &Value| match &r["state"] {
        // Only a string: serde would also read `{"done": null}` as a state.
        name @ Value::String(_) => serde_json::from_value(name.clone()).unwrap_or(State::Unknown),
        _ => State::Unknown,
    };
    let mut requests: Vec<Value> = records
        .iter()
        .filter(|r| state(r).waits_on_person())
        .filter(|r| {
            repo.is_none_or(|w| {
                r["repo"]
                    .as_str()
                    .is_some_and(|n| n.eq_ignore_ascii_case(w))
            })
        })
        .map(|r| {
            let mut out = json!({ "ai": ai_of(r, now) });
            for key in [
                "id",
                "repo",
                "number",
                "title",
                "url",
                "author",
                "draft",
                "state",
                "requested",
                "rerequest",
                "requestedAt",
                "firstSeenAt",
                "readAt",
                "events",
                "prState",
            ] {
                out[key] = r[key].clone();
            }
            // A request stays what it is when a watch found it as well.
            if r["received"].is_object() && r["requested"].as_bool() != Some(true) {
                out["received"] = json!({
                    "at": r["received"]["at"],
                    "waiting": r["received"]["waiting"],
                });
            }
            out
        })
        .collect();
    requests.sort_by(|a, b| {
        let key = |v: &Value| {
            (
                v["repo"].as_str().unwrap_or("").to_ascii_lowercase(),
                v["requestedAt"].as_str().unwrap_or("~").to_string(),
                v["number"].as_u64(),
            )
        };
        key(a).cmp(&key(b))
    });
    let count = |want: State| records.iter().filter(|r| state(r) == want).count();
    Ok(json!({
        "now": doc["now"],
        "lastSync": doc["lastSync"],
        "requests": requests,
        "waitingOnAuthor": count(State::WaitingOnAuthor),
        "done": count(State::Done),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: &str, repo: &str, state: &str, extra: Value) -> Value {
        let mut r = json!({"id": id, "repo": repo, "number": 1, "title": "T", "url": "u", "author": "alice", "draft": false,
            "state": state, "requested": true, "rerequest": false, "requestedAt": "20261001T000000Z", "prState": "open"});
        for (k, v) in extra.as_object().unwrap() {
            r[k] = v.clone();
        }
        r
    }

    #[test]
    fn what_waits_on_the_person_is_listed_with_its_reading_and_the_rest_only_counted() {
        let doc = json!({"now": 5, "lastSync": {"at": "x"}, "records": [
            rec("b/y#2", "B/Y", "ai-ready", json!({"rerequest": true, "ai": {"status": "ready", "sha": "s", "counts": {"attention": 1}, "stale": false}})),
            rec("a/x#1", "A/X", "requested", json!({})),
            rec("a/x#3", "A/X", "pushed", json!({"ai": {"status": "ready", "stale": true}})),
            rec("a/x#4", "A/X", "waiting-on-author", json!({})),
            rec("a/x#5", "A/X", "done", json!({})),
            rec("a/x#6", "A/X", "requested", json!({"ai": {"status": "failed", "error": "boom"}})),
        ]});
        let out = reviews_of(&doc, None).unwrap();
        let ids: Vec<&str> = out["requests"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["a/x#1", "a/x#3", "a/x#6", "b/y#2"]);
        assert_eq!(
            (out["waitingOnAuthor"].as_u64(), out["done"].as_u64()),
            (Some(1), Some(1))
        );
        let stage = |i: usize| {
            out["requests"][i]["ai"]["stage"]
                .as_str()
                .unwrap()
                .to_string()
        };
        assert_eq!(
            [stage(0), stage(1), stage(2), stage(3)],
            ["none", "stale", "failed", "ready"]
        );
        assert_eq!(out["requests"][2]["ai"]["error"], "boom");
        assert_eq!(out["requests"][3]["ai"]["counts"], json!({"attention": 1}));
        assert_eq!(out["requests"][3]["rerequest"], true);
        assert_eq!(out["requests"][0]["author"], "alice");
        assert_eq!(out["now"], 5);
    }

    #[test]
    fn a_repository_narrows_the_list_ignoring_case_and_a_document_with_nothing_is_an_empty_list() {
        let doc = json!({"records": [rec("a/x#1", "A/X", "requested", json!({})), rec("b/y#2", "B/Y", "requested", json!({}))]});
        let only = reviews_of(&doc, Some("a/x")).unwrap();
        assert_eq!(only["requests"].as_array().unwrap().len(), 1);
        assert_eq!(only["requests"][0]["id"], "a/x#1");
        assert_eq!(
            reviews_of(&doc, Some("c/z")).unwrap()["requests"],
            json!([])
        );
        assert_eq!(
            reviews_of(&json!({"records": []}), None).unwrap()["requests"],
            json!([])
        );
        // No list at all is an error, not an empty one.
        for bad in [json!({}), json!({"records": null}), json!({"records": {}})] {
            assert!(reviews_of(&bad, None).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_received_pull_request_is_told_apart_from_a_request() {
        let received = json!({"at": "t", "waiting": true, "standing": {}});
        let doc = json!({"records": [
            rec("a/x#1", "A/X", "requested", json!({"requested": false, "received": received})),
            rec("a/x#2", "A/X", "requested", json!({"received": received})),
        ]});
        let out = reviews_of(&doc, None).unwrap();
        let of = |id: &str| {
            let all = out["requests"].as_array().unwrap();
            all.iter().find(|r| r["id"] == id).unwrap()["received"].clone()
        };
        assert_eq!(of("a/x#1"), json!({"at": "t", "waiting": true}));
        assert_eq!(of("a/x#2"), Value::Null);
    }

    #[test]
    fn a_read_running_over_half_an_hour_is_hung_as_the_page_says() {
        let now = 1_800_000_000_i64;
        let at = |ago: i64| crate::infra::clock::utc_stamp(now - ago);
        let doc = json!({"now": now, "records": [
            rec("a/x#1", "A/X", "ai-reading", json!({"ai": {"status": "running", "launchedAt": at(1801)}})),
            rec("a/x#2", "A/X", "ai-reading", json!({"ai": {"status": "running", "launchedAt": at(1799)}})),
            rec("a/x#3", "A/X", "ai-reading", json!({"ai": {"status": "running"}})),
        ]});
        let out = reviews_of(&doc, None).unwrap();
        let stage = |i: usize| {
            out["requests"][i]["ai"]["stage"]
                .as_str()
                .unwrap()
                .to_string()
        };
        assert_eq!(
            [stage(0), stage(1), stage(2)],
            ["hung", "running", "running"]
        );
        assert_eq!(out["requests"][0]["ai"]["launchedAt"], at(1801));
    }

    #[test]
    fn a_record_with_no_state_this_binary_knows_is_not_listed() {
        let mut missing = rec("a/x#1", "A/X", "requested", json!({}));
        missing.as_object_mut().unwrap().remove("state");
        let doc = json!({"records": [
            missing,
            rec("a/x#2", "A/X", "requested", json!({"state": null})),
            rec("a/x#3", "A/X", "requested", json!({"state": 7})),
            rec("a/x#4", "A/X", "a-later-state", json!({})),
            // The other shape serde takes for a variant with no data: not a string, so not a state.
            rec("a/x#5", "A/X", "requested", json!({"state": {"requested": null}})),
            rec("a/x#6", "A/X", "requested", json!({"state": {"done": null}})),
        ]});
        let out = reviews_of(&doc, None).unwrap();
        assert_eq!(out["requests"], json!([]));
        assert_eq!(
            (out["waitingOnAuthor"].as_u64(), out["done"].as_u64()),
            (Some(0), Some(0))
        );
    }

    #[test]
    fn a_running_read_with_no_time_now_is_not_hung() {
        let doc = json!({"records": [
            rec("a/x#1", "A/X", "ai-reading", json!({"ai": {"status": "running", "launchedAt": "20000101T000000Z"}})),
        ]});
        let out = reviews_of(&doc, None).unwrap();
        assert_eq!(out["requests"][0]["ai"]["stage"], "running");
    }

    #[test]
    fn an_odd_field_the_list_does_not_read_leaves_the_stage_as_it_is() {
        let doc = json!({"records": [
            rec("a/x#1", "A/X", "ai-ready", json!({"ai": {"status": "ready", "sha": "s", "pid": "x"}})),
        ]});
        let out = reviews_of(&doc, None).unwrap();
        assert_eq!(
            out["requests"][0]["ai"],
            json!({"stage": "ready", "sha": "s"})
        );
    }

    #[test]
    fn a_list_never_synced_passes_its_null_last_sync_through() {
        let out = reviews_of(&json!({"now": 5, "lastSync": null, "records": []}), None).unwrap();
        assert!(out["lastSync"].is_null());
        assert_eq!(out["now"], 5);
    }
}
