//! A GitHub that answers in memory, standing in for `gh`.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::Instant;

use serde_json::{Value, json};

use crate::infra::gh::GhRun;

// ── a GitHub that answers in memory ──────────────────────────────────────────

#[derive(Clone)]
pub(super) struct Person {
    login: String,
    bot: bool,
}

pub(super) fn user(login: &str) -> Option<Person> {
    Some(Person {
        login: login.to_string(),
        bot: false,
    })
}

pub(super) fn bot(login: &str) -> Option<Person> {
    Some(Person {
        login: login.to_string(),
        bot: true,
    })
}

#[derive(Clone)]
pub(super) struct Comment {
    id: u64,
    author: Option<Person>,
    pub(super) editor: Option<Person>,
    body: String,
    created_at: String,
}

#[derive(Clone)]
pub(super) struct Issue {
    pub(super) title: String,
    pub(super) body: String,
    pub(super) updated_at: String,
    pub(super) author: Option<Person>,
    pub(super) editor: Option<Person>,
    pub(super) comments: Vec<Comment>,
    /// What GitHub says the count is, when it is not the number of comments.
    pub(super) total: Option<u64>,
    /// Reading this one fails.
    pub(super) unreadable: bool,
    pub(super) closed: bool,
    /// Who the issue is assigned to; a bot's login is in `bot_assignees` too.
    pub(super) assignees: Vec<String>,
}

pub(super) struct World {
    pub(super) private: Option<bool>,
    pub(super) issues: BTreeMap<u64, Issue>,
    /// Results of another repository the search returns as well.
    pub(super) foreign: Vec<(u64, String)>,
    /// What `collaborators/<login>/permission` answers; a login not here has `write`.
    pub(super) permissions: HashMap<String, Result<String, String>>,
    /// What `viewerCanAssign` answers.
    pub(super) viewer_can_assign: bool,
    /// An assignment that fails although it was applied.
    pub(super) assign_errs_but_applies: bool,
    /// The first read after we assign ourselves fails (once).
    pub(super) fail_read_after_assign: bool,
    fail_next_read: bool,
    /// A release that answers success and changes nothing.
    pub(super) unassign_ignored: bool,
    /// Who `gh` is logged in as.
    pub(super) viewer: String,
    pub(super) search_fails: bool,
    /// `gh` exits non-zero although it printed data.
    pub(super) exit_fails: bool,
    /// The comment count is left out of the answer.
    pub(super) no_total: bool,
    /// A key left out of every issue answer, wherever it is.
    pub(super) strip: Option<&'static str>,
    /// What happens to the issue when we assign ourselves.
    pub(super) close_on_assign: bool,
    pub(super) bot_edit_on_assign: bool,
    /// Logins that GitHub reports as bots when they are assigned.
    pub(super) bot_assignees: Vec<String>,
    /// How many assignees GitHub says there are, when it is not the number it lists.
    pub(super) assignee_total: Option<u64>,
    /// The count a search reports, instead of the number of issues.
    pub(super) issue_count: Option<u64>,
    /// The time the search reports for every issue, instead of the issue's own.
    pub(super) search_time: Option<String>,
    /// Run after we assigned ourselves.
    pub(super) after_assign: Option<Box<dyn Fn() + Send>>,
    /// Run after an issue was read.
    pub(super) after_read: Option<Box<dyn Fn() + Send>>,
    pub(super) assign_fails: bool,
    /// The assignment is accepted and does not show on the issue.
    pub(super) assign_does_not_stick: bool,
    pub(super) unassign_fails: bool,
    /// After we assign ourselves the issue claims to have this many comments.
    pub(super) total_after_assign: Option<u64>,
    /// Every login a call took off an issue.
    pub(super) unassigned: Vec<String>,
    /// Other accounts that get assigned at the moment we assign ourselves.
    pub(super) race_assignees: Vec<String>,
    /// Comments that land just before / after our assignment (an older version's claim comment,
    /// or a stranger's).
    pub(super) race_before: Vec<(Option<Person>, String)>,
    pub(super) race_after: Vec<(Option<Person>, String)>,
    calls: Vec<String>,
    /// Every `gh` call as it was made.
    pub(super) raw: Vec<String>,
    clock: u64,
    pub(super) next_id: u64,
}

pub(super) struct Fake(Mutex<World>);

impl Fake {
    pub(super) fn new() -> Fake {
        Fake(Mutex::new(World {
            private: Some(true),
            issues: BTreeMap::new(),
            foreign: Vec::new(),
            permissions: HashMap::new(),
            viewer_can_assign: true,
            assign_errs_but_applies: false,
            unassign_ignored: false,
            fail_read_after_assign: false,
            fail_next_read: false,
            viewer: "me".to_string(),
            search_fails: false,
            exit_fails: false,
            no_total: false,
            strip: None,
            close_on_assign: false,
            bot_edit_on_assign: false,
            bot_assignees: Vec::new(),
            assignee_total: None,
            issue_count: None,
            search_time: None,
            after_assign: None,
            after_read: None,
            assign_fails: false,
            assign_does_not_stick: false,
            unassign_fails: false,
            total_after_assign: None,
            unassigned: Vec::new(),
            race_assignees: Vec::new(),
            race_before: Vec::new(),
            race_after: Vec::new(),
            calls: Vec::new(),
            raw: Vec::new(),
            clock: 0,
            next_id: 1000,
        }))
    }

    pub(super) fn world(&self) -> std::sync::MutexGuard<'_, World> {
        self.0.lock().unwrap()
    }

    pub(super) fn add_issue(&self, number: u64, author: Option<Person>) {
        let mut w = self.world();
        let updated_at = tick(&mut w);
        w.issues.insert(
            number,
            Issue {
                title: format!("Issue {number}"),
                body: "It crashes.".to_string(),
                updated_at,
                author,
                editor: None,
                comments: Vec::new(),
                total: None,
                unreadable: false,
                closed: false,
                assignees: Vec::new(),
            },
        );
    }

    /// Somebody (a person, or another watch) is assigned to the issue.
    pub(super) fn assign(&self, number: u64, login: &str) {
        let mut w = self.world();
        let at = tick(&mut w);
        let issue = w.issues.get_mut(&number).unwrap();
        issue.assignees.push(login.to_string());
        issue.updated_at = at;
    }

    pub(super) fn assignees(&self, number: u64) -> Vec<String> {
        self.world().issues[&number].assignees.clone()
    }

    pub(super) fn comment(&self, number: u64, author: Option<Person>, body: &str) {
        let mut w = self.world();
        push_comment(&mut w, number, author, body);
    }

    /// Something changed that the text does not show (a label, say).
    pub(super) fn touch(&self, number: u64) {
        let mut w = self.world();
        let at = tick(&mut w);
        w.issues.get_mut(&number).unwrap().updated_at = at;
    }

    pub(super) fn edit_body(&self, number: u64, body: &str) {
        let mut w = self.world();
        let at = tick(&mut w);
        let issue = w.issues.get_mut(&number).unwrap();
        issue.body = body.to_string();
        issue.updated_at = at;
    }

    pub(super) fn calls(&self) -> Vec<String> {
        self.world().calls.clone()
    }

    pub(super) fn count(&self, prefix: &str) -> usize {
        self.calls()
            .iter()
            .filter(|c| c.starts_with(prefix))
            .count()
    }

    pub(super) fn run(
        &self,
        args: &[&str],
        input: Option<&[u8]>,
        _deadline: Instant,
    ) -> Result<GhRun, String> {
        let mut w = self.world();
        w.raw.push(args.join(" "));
        let ok = |stdout: String| {
            Ok(GhRun {
                ok: true,
                stdout,
                stderr: String::new(),
            })
        };
        let err = |stderr: &str| {
            Ok(GhRun {
                ok: false,
                stdout: String::new(),
                stderr: stderr.to_string(),
            })
        };
        match args {
            [
                "repo",
                "view",
                "github.com/acme/widget",
                "--json",
                "isPrivate",
            ] => {
                w.calls.push("repo view".to_string());
                match w.private {
                    Some(private) => ok(json!({ "isPrivate": private }).to_string()),
                    None => err("no such repository"),
                }
            }
            ["api", "--hostname", "github.com", "graphql", ..] => {
                let body: Value =
                    serde_json::from_slice(input.expect("graphql has a body")).unwrap();
                let query = body["query"].as_str().unwrap();
                assert!(
                    !query.contains("repo:"),
                    "a value was spliced into the document"
                );
                if query.contains("search(") {
                    w.calls.push("search".to_string());
                    if w.search_fails {
                        return err("HTTP 502");
                    }
                    ok(search_reply(&w, &body["variables"]).to_string())
                } else if w.exit_fails {
                    Ok(GhRun {
                        ok: false,
                        stdout: issue_reply(
                            &w.issues[&body["variables"]["number"].as_u64().unwrap()],
                            false,
                            &w,
                        )
                        .to_string(),
                        stderr: "partial".to_string(),
                    })
                } else {
                    let number = body["variables"]["number"].as_u64().unwrap();
                    w.calls.push(format!("issue {number}"));
                    if std::mem::take(&mut w.fail_next_read) {
                        return err("HTTP 500");
                    }
                    match w.issues.get(&number) {
                        Some(issue) if !issue.unreadable => {
                            let reply =
                                strip_key(issue_reply(issue, w.no_total, &w), w.strip).to_string();
                            if let Some(hook) = &w.after_read {
                                hook();
                            }
                            ok(reply)
                        }
                        Some(_) => err("HTTP 500"),
                        None => ok(json!({"data": {"repository": {"issue": null}}}).to_string()),
                    }
                }
            }
            ["api", "--hostname", "github.com", "user", "--jq", ".login"] => {
                w.calls.push("viewer".to_string());
                let viewer = w.viewer.clone();
                ok(format!("{viewer}\n"))
            }
            ["api", "--hostname", "github.com", path] if path.ends_with("/permission") => {
                let login = path.split('/').nth(4).unwrap().to_string();
                w.calls.push(format!("permission {login}"));
                match w.permissions.get(&login) {
                    Some(Ok(permission)) => ok(json!({ "permission": permission }).to_string()),
                    Some(Err(why)) => err(why),
                    None => ok(json!({ "permission": "write" }).to_string()),
                }
            }
            [
                "api",
                "--hostname",
                "github.com",
                "-X",
                "POST",
                path,
                "--input",
                "-",
            ] if path.ends_with("/assignees") => {
                let number: u64 = path.split('/').nth(4).unwrap().parse().unwrap();
                assert!(path.starts_with("repos/acme/widget/issues/"), "{path}");
                w.calls.push(format!("assign {number}"));
                if w.assign_fails {
                    return err("cannot assign");
                }
                let body: Value = serde_json::from_slice(input.expect("a body")).unwrap();
                let logins: Vec<String> = body["assignees"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|l| l.as_str().unwrap().to_string())
                    .collect();
                for (author, text) in w.race_before.clone() {
                    push_comment(&mut w, number, author, &text);
                }
                for login in w.race_assignees.clone() {
                    let issue = w.issues.get_mut(&number).unwrap();
                    if !issue.assignees.contains(&login) {
                        issue.assignees.push(login);
                    }
                }
                if !w.assign_does_not_stick {
                    // Only the accounts named are added: nobody else is touched.
                    let issue = w.issues.get_mut(&number).unwrap();
                    for login in logins {
                        if !issue.assignees.contains(&login) {
                            issue.assignees.push(login);
                        }
                    }
                }
                for (author, text) in w.race_after.clone() {
                    push_comment(&mut w, number, author, &text);
                }
                let at = tick(&mut w);
                w.issues.get_mut(&number).unwrap().updated_at = at;
                if let Some(total) = w.total_after_assign {
                    w.issues.get_mut(&number).unwrap().total = Some(total);
                }
                if w.close_on_assign {
                    w.issues.get_mut(&number).unwrap().closed = true;
                }
                if w.bot_edit_on_assign {
                    w.issues.get_mut(&number).unwrap().editor = bot("ci");
                }
                if let Some(hook) = &w.after_assign {
                    hook();
                }
                if std::mem::take(&mut w.fail_read_after_assign) {
                    w.fail_next_read = true;
                }
                if w.assign_errs_but_applies {
                    return err("timed out");
                }
                ok(assignees_reply(&w, number))
            }
            [
                "api",
                "--hostname",
                "github.com",
                "-X",
                "DELETE",
                path,
                "--input",
                "-",
            ] if path.ends_with("/assignees") => {
                let number: u64 = path.split('/').nth(4).unwrap().parse().unwrap();
                w.calls.push(format!("unassign {number}"));
                if w.unassign_fails {
                    return err("cannot unassign");
                }
                let body: Value = serde_json::from_slice(input.expect("a body")).unwrap();
                let logins: Vec<String> = body["assignees"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|l| l.as_str().unwrap().to_string())
                    .collect();
                w.unassigned.extend(logins.iter().cloned());
                if !w.unassign_ignored {
                    w.issues
                        .get_mut(&number)
                        .unwrap()
                        .assignees
                        .retain(|a| !logins.contains(a));
                    let at = tick(&mut w);
                    w.issues.get_mut(&number).unwrap().updated_at = at;
                }
                ok(assignees_reply(&w, number))
            }
            other => panic!("unexpected gh call: {other:?}"),
        }
    }
}

/// What the assignee endpoints answer: the issue, with the assignees it has now.
fn assignees_reply(w: &World, number: u64) -> String {
    let assignees: Vec<Value> = w.issues[&number]
        .assignees
        .iter()
        .map(|login| json!({ "login": login }))
        .collect();
    json!({ "number": number, "assignees": assignees }).to_string()
}

fn tick(w: &mut World) -> String {
    w.clock += 1;
    format!(
        "2026-02-01T{:02}:{:02}:{:02}Z",
        w.clock / 3600,
        (w.clock / 60) % 60,
        w.clock % 60
    )
}

fn push_comment(w: &mut World, number: u64, author: Option<Person>, body: &str) {
    let at = tick(w);
    w.next_id += 1;
    let id = w.next_id;
    let issue = w.issues.get_mut(&number).unwrap();
    issue.comments.push(Comment {
        id,
        author,
        editor: None,
        body: body.to_string(),
        created_at: at.clone(),
    });
    issue.updated_at = at;
}

fn person_json(person: &Option<Person>) -> Value {
    match person {
        Some(p) => json!({ "login": p.login, "__typename": if p.bot { "Bot" } else { "User" } }),
        None => Value::Null,
    }
}

fn strip_key(mut value: Value, key: Option<&str>) -> Value {
    fn go(value: &mut Value, key: &str) {
        match value {
            Value::Object(map) => {
                map.remove(key);
                map.values_mut().for_each(|v| go(v, key));
            }
            Value::Array(items) => items.iter_mut().for_each(|v| go(v, key)),
            _ => {}
        }
    }
    if let Some(key) = key {
        go(&mut value, key);
    }
    value
}

fn edited(editor: &Option<Person>) -> Value {
    if editor.is_some() {
        json!("2026-02-01T00:00:00Z")
    } else {
        Value::Null
    }
}

fn issue_reply(issue: &Issue, no_total: bool, w: &World) -> Value {
    let nodes: Vec<Value> = issue
        .comments
        .iter()
        .map(|c| {
            json!({
                "fullDatabaseId": c.id.to_string(), "author": person_json(&c.author), "editor": person_json(&c.editor),
                "lastEditedAt": edited(&c.editor), "body": c.body, "createdAt": c.created_at,
            })
        })
        .collect();
    let mut comments = json!({ "nodes": nodes });
    if !no_total {
        comments["totalCount"] = json!(issue.total.unwrap_or(nodes.len() as u64));
    }
    let actors: Vec<Value> = issue
        .assignees
        .iter()
        .map(|login| json!({ "__typename": if w.bot_assignees.contains(login) { "Bot" } else { "User" }, "login": login }))
        .collect();
    let assigned =
        json!({ "totalCount": w.assignee_total.unwrap_or(actors.len() as u64), "nodes": actors });
    json!({"data": {"repository": {"issue": {
        "assignedActors": assigned, "viewerCanAssign": w.viewer_can_assign,
        "title": issue.title, "state": if issue.closed { "CLOSED" } else { "OPEN" },
        "body": issue.body, "updatedAt": issue.updated_at,
        "author": person_json(&issue.author), "editor": person_json(&issue.editor),
        "lastEditedAt": edited(&issue.editor), "comments": comments,
    }}}})
}

fn search_reply(w: &World, variables: &Value) -> Value {
    let q = variables["q"].as_str().unwrap();
    assert!(
        q.starts_with("repo:acme/widget is:issue is:open sort:created-asc"),
        "{q}"
    );
    let mut all: Vec<Value> = w
        .issues
        .iter()
        .map(|(n, i)| json!({ "number": n, "updatedAt": w.search_time.clone().unwrap_or(i.updated_at.clone()), "repository": { "nameWithOwner": "acme/widget" } }))
        .collect();
    for (n, nwo) in &w.foreign {
        all.push(json!({ "number": n, "updatedAt": "2026-01-01T00:00:00Z", "repository": { "nameWithOwner": nwo } }));
    }
    // A node that is not an issue is empty.
    all.push(json!({}));
    let from: usize = variables["cursor"]
        .as_str()
        .map_or(0, |c| c.parse().unwrap());
    let page: Vec<Value> = all.iter().skip(from).take(100).cloned().collect();
    let more = from + 100 < all.len();
    json!({"data": {"search": {
        "issueCount": w.issue_count.unwrap_or(w.issues.len() as u64 + w.foreign.len() as u64),
        "pageInfo": { "hasNextPage": more, "endCursor": (from + 100).to_string() },
        "nodes": page,
    }}})
}
