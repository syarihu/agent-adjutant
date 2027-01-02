//! The watches the page lists and shows: every repository hub's watches with where each stands,
//! the repositories a hub may still watch, and one watch with its issues.
//!
//! Reads records only, bar the visibility of a repository (`repos`), which is asked of `gh` and
//! kept for a while. Times are the stamps the records carry; nothing here moves by itself, so a
//! page that polls it gets the same document until a record changes.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::board::Server;
use crate::registry::{Address, Context, addresses};
use crate::watch::{self, Listed, Role, Target, Visibility};

/// How long a visibility that was read is kept.
const VISIBILITY_KEPT: Duration = Duration::from_secs(600);
/// How long one that could not be read is kept: short, so a `gh` that comes back is noticed.
const UNKNOWN_KEPT: Duration = Duration::from_secs(60);

/// What was last read of each repository's visibility. The page asks for the repositories when a
/// form opens, and `gh` is not asked for each of them each time.
pub struct VisibilityCache {
    seen: Mutex<Vec<(String, Instant, Visibility)>>,
}

impl VisibilityCache {
    pub const fn new() -> Self {
        Self {
            seen: Mutex::new(Vec::new()),
        }
    }

    /// The visibility of `repo`: the one kept, else what `lookup` says. `lookup` runs without
    /// the lock, since `gh` can take a while.
    pub fn get(&self, repo: &str, now: Instant, lookup: &dyn Fn(&str) -> Visibility) -> Visibility {
        let kept = |seen: &Vec<(String, Instant, Visibility)>| {
            seen.iter()
                .find(|(r, _, _)| r == repo)
                .filter(|(_, at, v)| {
                    let ttl = if *v == Visibility::Unknown {
                        UNKNOWN_KEPT
                    } else {
                        VISIBILITY_KEPT
                    };
                    now.saturating_duration_since(*at) < ttl
                })
                .map(|(_, _, v)| *v)
        };
        if let Some(v) = self.seen.lock().ok().and_then(|seen| kept(&seen)) {
            return v;
        }
        let found = lookup(repo);
        if let Ok(mut seen) = self.seen.lock() {
            seen.retain(|(r, _, _)| r != repo);
            seen.push((repo.to_string(), now, found));
        }
        found
    }
}

impl Default for VisibilityCache {
    fn default() -> Self {
        Self::new()
    }
}

/// The cache the resident answers from.
pub static VISIBILITY: VisibilityCache = VisibilityCache::new();

/// A watch as the page reads it: its settings, where it stands and what the polling last found.
fn watch_json(listed: &Listed) -> Value {
    let watch = &listed.watch;
    json!({
        "repo": watch.repo,
        "role": watch.role,
        "state": listed.state,
        "condition": watch.condition,
        "query": watch.query,
        "proposedQuery": watch.proposed_query,
        "writeAccessCheck": watch.write_access_check,
        "cleanupAfterDraft": watch.cleanup_after_draft,
        "readyWhenDone": watch.ready_when_done,
        "startWorker": watch.start_worker,
        "generation": watch.generation,
        // Which watch this is: one removed and added again has another, so a page can say which one it meant.
        "nonce": watch.nonce,
        "poll": listed.poll.as_ref().map(|poll| json!({
            "checkedAt": poll.checked_at,
            "visibility": poll.visibility,
            "error": poll.error,
        })),
        "counts": listed.counts,
        "errors": listed.errors,
    })
}

/// Whether `address` is of a repository's own hub: the only one that has watches.
fn is_repo_hub(address: &Address) -> bool {
    address.hub.is_none()
}

/// Every repository hub's watches (`GET /api/watches`), each read on its own: a watch (or one of its issue
/// records) that cannot be read is named in `errors` with its repository, and the healthy ones are listed.
/// A list without it would read as a hub with none. A hub whose directory cannot be listed is named
/// by its slug alone.
pub fn all_watches(root: &std::path::Path) -> Value {
    let mut rows = Vec::new();
    let mut errors = Vec::new();
    let hubs: Vec<Address> = addresses(root).into_iter().filter(is_repo_hub).collect();
    for (address, role) in hubs
        .iter()
        .flat_map(|a| Role::ALL.into_iter().map(move |role| (a, role)))
    {
        let each = match watch::list_each(root, &address.slug, role) {
            Ok(each) => each,
            Err(e) => {
                errors.push(json!({ "slug": address.slug, "role": role, "error": e }));
                continue;
            }
        };
        for entry in each {
            match entry {
                Ok(w) => match watch::overview(root, &address.slug, Target::new(&w.repo, role)) {
                    Ok(l) => {
                        let mut row = watch_json(&l);
                        row["slug"] = json!(address.slug);
                        row["hubRepo"] = json!(address.nwo);
                        rows.push(row);
                    }
                    Err(e) => {
                        errors.push(json!({ "slug": address.slug, "role": role, "repo": w.repo, "error": e }))
                    }
                },
                Err(broken) => errors.push(
                    json!({ "slug": address.slug, "role": role, "repo": broken.repo, "error": broken.error }),
                ),
            }
        }
    }
    json!({ "watches": rows, "errors": errors })
}

/// The repositories `ctx`'s hub may watch, with each one's visibility and whether a watch of it
/// exists already.
pub fn watchable(
    ctx: &Context,
    cache: &VisibilityCache,
    lookup: &dyn Fn(&str) -> Visibility,
    now: Instant,
) -> Result<Value, String> {
    // A watch whose record cannot be read still exists: its repository is not offered for a second one.
    let existing = |role: Role| -> Result<Vec<String>, String> {
        Ok(watch::list_each(&ctx.state, &ctx.repo.slug, role)?
            .into_iter()
            .map(|w| match w {
                Ok(w) => w.repo,
                Err(broken) => broken.repo,
            })
            .collect())
    };
    let (issues, prs) = (existing(Role::Issues)?, existing(Role::Prs)?);
    let own = ctx.repo.nwo.to_ascii_lowercase();
    let repos: Vec<Value> = watch::watchable_repos(ctx)
        .into_iter()
        .map(|repo| {
            json!({
                "repo": repo,
                "visibility": cache.get(&repo, now, lookup),
                "watched": issues.contains(&repo),
                // Pull requests are received for the hub's own repository only.
                "prs": repo == own,
                "prsWatched": prs.contains(&repo),
            })
        })
        .collect();
    Ok(json!({ "slug": ctx.repo.slug, "nwo": ctx.repo.nwo, "repos": repos }))
}

/// One watch of this board with its issues (`GET /api/watches/<owner>/<repo>`): the ones a task
/// was made from, the ones on their way, and the ones that were left. A title is the one of text
/// that passed the checks.
///
/// For a watch of pull requests: the ones that were received, that wait, and that were left.
pub fn watch_detail<'a>(server: &Server, target: impl Into<Target<'a>>) -> Result<Value, String> {
    let target = target.into();
    let (root, slug) = (&server.ctx.state, server.ctx.repo.slug.as_str());
    let listed = watch::overview(root, slug, target)?;
    let items = match target.role {
        Role::Issues => json!(watch::items(root, slug, target.repo)?),
        Role::Prs => json!(watch::pr_items(root, slug, target.repo)?),
    };
    let mut doc = watch_json(&listed);
    doc["slug"] = json!(slug);
    doc["items"] = items;
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn repo_info(main: &str, hub: Option<&str>) -> crate::kernel::identity::RepoInfo {
        let slug = crate::kernel::identity::slug_for("acme/widget", hub);
        crate::kernel::identity::RepoInfo {
            main: main.to_string(),
            nwo: "acme/widget".to_string(),
            repo: "widget".to_string(),
            hub: hub.map(str::to_string),
            hub_name: format!("adjutant-{slug}"),
            slug,
            nwo_source: "dirname",
        }
    }

    #[test]
    fn a_visibility_is_kept_for_a_while_and_an_unknown_one_for_less() {
        let cache = VisibilityCache::new();
        let asked = Cell::new(0);
        let lookup = |_: &str| {
            asked.set(asked.get() + 1);
            Visibility::Private
        };
        let t0 = Instant::now();
        assert_eq!(cache.get("a/b", t0, &lookup), Visibility::Private);
        assert_eq!(
            cache.get("a/b", t0 + Duration::from_secs(599), &lookup),
            Visibility::Private
        );
        assert_eq!(asked.get(), 1);
        // Another repository is another question, and the old one is asked again once it is stale.
        cache.get("a/c", t0, &lookup);
        assert_eq!(asked.get(), 2);
        cache.get("a/b", t0 + Duration::from_secs(601), &lookup);
        assert_eq!(asked.get(), 3);

        let unknown = |_: &str| {
            asked.set(asked.get() + 1);
            Visibility::Unknown
        };
        let before = asked.get();
        assert_eq!(cache.get("x/y", t0, &unknown), Visibility::Unknown);
        cache.get("x/y", t0 + Duration::from_secs(30), &unknown);
        assert_eq!(asked.get(), before + 1);
        cache.get("x/y", t0 + Duration::from_secs(61), &unknown);
        assert_eq!(asked.get(), before + 2);
    }

    #[test]
    fn the_watchable_repositories_say_visibility_and_whether_they_are_watched() {
        let sandbox = crate::testing::Sandbox::new(
            r#"{"repos": {"acme/widget": {"taskSources": [{"type": "github", "issueRepo": "acme/tracker"}]}}}"#,
        );
        let ctx = crate::registry::context_at(repo_info("/tmp/x", None), sandbox.state()).unwrap();
        crate::testing::seed_watch(&ctx.state, &ctx.repo.slug, "acme/tracker", &[]);
        let lookup = |repo: &str| {
            if repo == "acme/widget" {
                Visibility::Public
            } else {
                Visibility::Unknown
            }
        };
        let doc = watchable(&ctx, &VisibilityCache::new(), &lookup, Instant::now()).unwrap();
        assert_eq!(doc["slug"], ctx.repo.slug.as_str());
        assert_eq!(
            doc["repos"],
            json!([
                {"repo": "acme/widget", "visibility": "public", "watched": false, "prs": true, "prsWatched": false},
                {"repo": "acme/tracker", "visibility": "unknown", "watched": true, "prs": false, "prsWatched": false},
            ])
        );
    }

    #[test]
    fn the_list_has_the_repository_hubs_watches_and_names_a_board_it_could_not_read() {
        let sandbox = crate::testing::Sandbox::empty();
        let root = sandbox.state();
        let main = tempfile::tempdir().unwrap();
        let main = main.path().to_string_lossy().to_string();
        let own = repo_info(&main, None);
        let parent = repo_info(&main, Some("ALPHA-1"));
        crate::registry::note_board(&root, &own);
        crate::registry::note_board(&root, &parent);
        crate::testing::seed_watch(&root, &own.slug, "acme/widget", &[1, 2]);
        // A parent-task hub has no watches, and one that was written there is not listed.
        crate::testing::seed_watch(&root, &parent.slug, "acme/widget", &[1]);

        let doc = all_watches(&root);
        let rows = doc["watches"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row["slug"], own.slug.as_str());
        assert_eq!(row["hubRepo"], "acme/widget");
        assert_eq!(row["repo"], "acme/widget");
        assert_eq!(row["state"], "running");
        assert_eq!(row["condition"], "crashes");
        assert_eq!(row["query"], "label:bug");
        assert_eq!(row["proposedQuery"], Value::Null);
        assert_eq!(row["writeAccessCheck"], false);
        assert_eq!(row["generation"], 1);
        assert_eq!(
            row["poll"],
            json!({"checkedAt": "20260101T000100Z", "visibility": "private", "error": null})
        );
        assert_eq!(row["counts"]["waiting"], 2);
        assert_eq!(doc["errors"], json!([]));
        // The same records give the same document: nothing in it ticks.
        assert_eq!(all_watches(&root), doc);

        // A watch that cannot be read is said, not dropped.
        std::fs::write(
            root.join("watch")
                .join(&own.slug)
                .join("acme/widget/watch.json"),
            "not json",
        )
        .unwrap();
        let broken = all_watches(&root);
        assert!(broken["watches"].as_array().unwrap().is_empty());
        assert_eq!(broken["errors"][0]["slug"], own.slug.as_str());
    }

    #[test]
    fn one_broken_record_leaves_the_other_watches_of_the_hub_listed() {
        let sandbox = crate::testing::Sandbox::empty();
        let root = sandbox.state();
        let main = tempfile::tempdir().unwrap();
        let own = repo_info(&main.path().to_string_lossy(), None);
        crate::registry::note_board(&root, &own);
        crate::testing::seed_watch(&root, &own.slug, "acme/widget", &[1]);
        crate::testing::seed_watch(&root, &own.slug, "acme/tracker", &[2]);
        // An issue record of one watch cannot be parsed.
        std::fs::write(
            root.join("watch")
                .join(&own.slug)
                .join("acme/tracker/issues/2.json"),
            "not json",
        )
        .unwrap();
        let doc = all_watches(&root);
        let repos: Vec<&str> = doc["watches"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["repo"].as_str().unwrap())
            .collect();
        assert_eq!(repos, vec!["acme/widget"]);
        let errors = doc["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 1, "{doc}");
        assert_eq!(errors[0]["repo"], "acme/tracker");
        assert_eq!(errors[0]["slug"], own.slug.as_str());
        assert!(errors[0]["error"].as_str().unwrap().contains("2.json"));
    }

    #[test]
    fn a_watch_is_shown_with_its_issues_sorted_by_what_became_of_them() {
        let sandbox = crate::testing::Sandbox::empty();
        let ctx = crate::registry::context_at(repo_info("/tmp/x", None), sandbox.state()).unwrap();
        crate::testing::seed_watch(&ctx.state, &ctx.repo.slug, "acme/widget", &[7]);
        let dir = ctx
            .state
            .join("watch")
            .join(&ctx.repo.slug)
            .join("acme/widget/issues");
        // A skipped one with text, and one whose check failed with text left over from before.
        std::fs::write(
            dir.join("8.json"),
            json!({"number": 8, "url": "https://github.com/acme/widget/issues/8",
                   "updatedAt": "20260101T000000Z", "checkedAt": "20260101T000100Z",
                   "generation": 1, "check": {"state": "passed"},
                   "decision": {"state": "skip", "reason": "not a bug", "at": "20260102T000000Z"}})
            .to_string(),
        )
        .unwrap();
        std::fs::copy(dir.join("text/7.json"), dir.join("text/8.json")).unwrap();
        std::fs::write(
            dir.join("9.json"),
            json!({"number": 9, "url": "https://github.com/acme/widget/issues/9",
                   "checkedAt": "20260101T000100Z", "generation": 1,
                   "check": {"state": "failed", "reason": "no-write-access", "detail": "bob cannot write"},
                   "decision": {"state": "none"}})
            .to_string(),
        )
        .unwrap();
        std::fs::copy(dir.join("text/7.json"), dir.join("text/9.json")).unwrap();

        let server = crate::board::Server {
            ctx,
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
        };
        let doc = watch_detail(&server, "acme/widget").unwrap();
        assert_eq!(doc["state"], "running");
        assert_eq!(doc["slug"], server.ctx.repo.slug.as_str());
        assert_eq!(doc["items"]["started"], json!([]));
        assert_eq!(doc["items"]["waiting"][0]["number"], 7);
        assert_eq!(doc["items"]["waiting"][0]["state"], "undecided");
        assert_eq!(doc["items"]["waiting"][0]["title"], "Issue 7");
        let skipped = doc["items"]["skipped"].as_array().unwrap();
        let by = |n: u64| skipped.iter().find(|s| s["number"] == n).unwrap();
        assert_eq!(by(8)["kind"], "skip");
        assert_eq!(by(8)["reason"], "not a bug");
        assert_eq!(by(8)["title"], "Issue 7");
        assert_eq!(by(9)["kind"], "check");
        assert_eq!(by(9)["reason"], "no-write-access");
        assert_eq!(by(9)["detail"], "bob cannot write");
        // Text that did not pass is not served, whatever sits in its file.
        assert_eq!(by(9)["title"], Value::Null);
        assert!(!doc.to_string().contains("It crashes"));
        assert!(watch_detail(&server, "acme/other").is_err());
    }
}
