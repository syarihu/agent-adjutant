//! What GitHub says about a watched repository's issues, and the one thing the watch writes
//! there: its own account as an assignee (added when it claims an issue, taken off when it gives
//! the claim back), through the endpoints that change only that account. It posts no comment and sets no label.
//!
//! Every `gh` call goes through one runner argument, so the tests answer without a network.
//! Nothing a person or a stranger wrote is spliced into a GraphQL document or an argument: the
//! search query and every number travel as GraphQL variables in a body on stdin.

use super::*;

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::infra::gh::GhRun;

/// The only host a watch talks to: the issue URLs it records are github.com's, and a `gh` whose
/// default host is another would otherwise answer about a different issue of the same name.
const HOST: &str = "github.com";

/// Runs `gh` with these arguments and the given stdin, and gives up at the deadline.
pub(crate) type Gh<'a> =
    &'a (dyn Fn(&[&str], Option<&[u8]>, Instant) -> Result<GhRun, String> + Sync);

/// The real runner.
pub(super) fn run_gh(
    args: &[&str],
    input: Option<&[u8]>,
    deadline: Instant,
) -> Result<GhRun, String> {
    crate::infra::gh::run_with_input(None, args, input, deadline)
}

fn deadline() -> Instant {
    Instant::now() + crate::infra::env::deadline(Duration::from_secs(30))
}

fn said(run: &GhRun) -> String {
    if run.stderr.trim().is_empty() {
        "gh exited without succeeding".to_string()
    } else {
        run.stderr.trim().to_string()
    }
}

/// Ask GitHub's GraphQL endpoint `query` with `variables`. Any `errors` in the reply is an error
/// of this call: a half-answered read is not one a check may be made on.
fn graphql(gh: Gh, query: &str, variables: &Value) -> Result<Value, String> {
    let body = json!({ "query": query, "variables": variables }).to_string();
    let run = gh(
        &[
            "api",
            "--hostname",
            HOST,
            "graphql",
            "-H",
            "Content-Type: application/json",
            "--input",
            "-",
        ],
        Some(body.as_bytes()),
        deadline(),
    )?;
    let parsed = serde_json::from_str::<Value>(&run.stdout);
    // GraphQL answers a request that did some of its work with data and errors together and `gh`
    // exits 1: that is a failure here, since a half-answered read is not one to check.
    if !run.ok {
        return Err(match &parsed {
            Ok(reply) => reply
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| said(&run)),
            Err(_) => said(&run),
        });
    }
    let Ok(reply) = parsed else {
        return Err("gh answered something that is not JSON".to_string());
    };
    if let Some(message) = reply.get("message").and_then(Value::as_str)
        && reply.get("data").is_none()
    {
        return Err(message.to_string());
    }
    if let Some(errors) = reply.get("errors").and_then(Value::as_array)
        && !errors.is_empty()
    {
        let message = errors[0]
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("GraphQL answered with errors");
        return Err(message.to_string());
    }
    if reply.get("data").is_none_or(Value::is_null) {
        return Err("GitHub answered no data".to_string());
    }
    Ok(reply)
}

/// Whether the repository is private. `None` when it could not be read: the caller treats the
/// repository as public then, which only makes the checks stricter.
pub(super) fn is_private(gh: Gh, repo: &str) -> Option<bool> {
    let run = gh(
        &[
            "repo",
            "view",
            &format!("{HOST}/{repo}"),
            "--json",
            "isPrivate",
        ],
        None,
        deadline(),
    )
    .ok()?;
    if !run.ok {
        return None;
    }
    serde_json::from_str::<Value>(&run.stdout)
        .ok()?
        .get("isPrivate")?
        .as_bool()
}

/// One open issue, or pull request, a search found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Found {
    pub number: u64,
    pub updated_at: String,
    /// The repository as GitHub spells it.
    pub nwo: String,
}

/// What the search found, and whether GitHub cut it short.
pub(super) struct Search {
    pub found: Vec<Found>,
    pub truncated: bool,
}

/// GitHub answers at most this many search results, 100 a page.
const SEARCH_PAGES: usize = 10;

const SEARCH: &str = "query($q: String!, $cursor: String) { search(type: ISSUE, query: $q, first: 100, after: $cursor) { issueCount pageInfo { hasNextPage endCursor } nodes { ... on Issue { number updatedAt repository { nameWithOwner } } } } }";

const SEARCH_PRS: &str = "query($q: String!, $cursor: String) { search(type: ISSUE, query: $q, first: 100, after: $cursor) { issueCount pageInfo { hasNextPage endCursor } nodes { ... on PullRequest { number updatedAt repository { nameWithOwner } } } } }";

/// The open issues of `repo` (pull requests, for that role) that `query` finds, oldest first,
/// numbers and times only. Whatever the query says, a result of another repository is dropped.
pub(super) fn search(gh: Gh, repo: &str, role: Role, query: &str) -> Result<Search, String> {
    let (document, kind) = match role {
        Role::Issues => (SEARCH, "is:issue"),
        Role::Prs => (SEARCH_PRS, "is:pr"),
    };
    let q = format!("repo:{repo} {kind} is:open sort:created-asc {query}");
    let mut found: Vec<Found> = Vec::new();
    let mut cursor = Value::Null;
    let mut truncated = false;
    let mut seen = 0u64;
    let mut reported = 0u64;
    for page in 1..=SEARCH_PAGES {
        let reply = graphql(gh, document, &json!({ "q": q, "cursor": cursor }))?;
        let search = &reply["data"]["search"];
        let nodes = search["nodes"]
            .as_array()
            .ok_or("GitHub answered a search with no results list")?;
        seen += nodes.len() as u64;
        reported = search["issueCount"]
            .as_u64()
            .ok_or("GitHub answered a search with no issueCount")?;
        for node in nodes {
            // A node of the other kind is `{}`.
            let (Some(number), Some(updated_at), Some(nwo)) = (
                node["number"].as_u64(),
                node["updatedAt"].as_str(),
                node["repository"]["nameWithOwner"].as_str(),
            ) else {
                continue;
            };
            if !nwo.eq_ignore_ascii_case(repo) || found.iter().any(|f| f.number == number) {
                continue;
            }
            found.push(Found {
                number,
                updated_at: updated_at.to_string(),
                nwo: nwo.to_string(),
            });
        }
        if search["pageInfo"]["hasNextPage"].as_bool() != Some(true) {
            break;
        }
        truncated = page == SEARCH_PAGES;
        cursor = match search["pageInfo"]["endCursor"].as_str() {
            Some(next) => json!(next),
            None => return Err("GitHub answered a search page with no cursor".to_string()),
        };
    }
    // GitHub stops paging at 1000 results and says there are no more pages: the count says how
    // many matched.
    Ok(Search {
        found,
        truncated: truncated || reported > seen,
    })
}

const ISSUE: &str = "query($owner: String!, $name: String!, $number: Int!) { repository(owner: $owner, name: $name) { issue(number: $number) { title body updatedAt state lastEditedAt author { login __typename } editor { login __typename } comments(first: 100) { totalCount nodes { fullDatabaseId author { login __typename } editor { login __typename } lastEditedAt body createdAt } } assignedActors(first: 20) { totalCount nodes { __typename ... on Actor { login } } } viewerCanAssign } } }";

/// An author or editor object: `None` when GitHub says null (an account that is gone). An object
/// without its login or its `__typename` is an error, never an account that is "not a bot".
fn author_of(value: &Value) -> Result<Option<Author>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let login = value["login"]
        .as_str()
        .filter(|l| !l.is_empty())
        .ok_or("GitHub answered an account with no login")?;
    let typename = value["__typename"]
        .as_str()
        .ok_or("GitHub answered an account with no __typename")?;
    Ok(Some(Author {
        login: login.to_string(),
        bot: typename == "Bot" || login.ends_with("[bot]"),
    }))
}

/// The value under `key`, which must be there (null counts: a missing key is not an answer).
fn present<'a>(node: &'a Value, key: &str) -> Result<&'a Value, String> {
    node.get(key)
        .ok_or_else(|| format!("GitHub answered with no {key}"))
}

/// Who edited a node last: `None` when it was never edited.
fn editor_of(node: &Value) -> Result<Option<Editor>, String> {
    let (edited, editor) = (present(node, "lastEditedAt")?, present(node, "editor")?);
    if edited.is_null() && editor.is_null() {
        return Ok(None);
    }
    Ok(Some(match author_of(editor)? {
        Some(author) => Editor::By(author),
        None => Editor::Gone,
    }))
}

fn required<'a>(node: &'a Value, key: &str, what: &str) -> Result<&'a str, String> {
    node[key]
        .as_str()
        .ok_or_else(|| format!("GitHub answered {what} with no {key}"))
}

/// The logins an issue is assigned to. `assignedActors` also lists bot assignees such as Copilot,
/// which `assignees` leaves out. A node without a login, or more assignees than were read, is an
/// error: who holds the issue cannot be told from part of the list.
fn assignees_of(issue: &Value) -> Result<Vec<String>, String> {
    let actors = &issue["assignedActors"];
    let nodes = actors["nodes"]
        .as_array()
        .ok_or("GitHub answered an issue with no assignees list")?;
    let total = actors["totalCount"]
        .as_u64()
        .ok_or("GitHub answered an issue with no assignee count")?;
    if total > nodes.len() as u64 {
        return Err(format!(
            "GitHub answered {total} assignees and only {} were read",
            nodes.len()
        ));
    }
    nodes
        .iter()
        .map(|node| {
            node["login"]
                .as_str()
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .ok_or_else(|| "GitHub answered an assignee with no login".to_string())
        })
        .collect()
}

/// One issue as it is now: its text, who wrote and last edited it, its first 100 comments and who
/// it is assigned to. A field the checks need that GitHub did not send is an error, never a default.
pub(super) fn read_issue(gh: Gh, repo: &str, number: u64) -> Result<IssueData, String> {
    let (owner, name) = repo.split_once('/').ok_or("not an owner/repo")?;
    let reply = graphql(
        gh,
        ISSUE,
        &json!({ "owner": owner, "name": name, "number": number }),
    )?;
    let issue = &reply["data"]["repository"]["issue"];
    if !issue.is_object() {
        return Err(format!("{repo}#{number} was not found"));
    }
    let mut comments = Vec::new();
    for c in issue["comments"]["nodes"]
        .as_array()
        .ok_or("GitHub answered an issue with no comments list")?
    {
        comments.push(CommentData {
            // A string: the id is a BigInt, which GraphQL answers as text.
            database_id: c["fullDatabaseId"]
                .as_str()
                .and_then(|id| id.parse::<u64>().ok())
                .ok_or("GitHub answered a comment with no usable fullDatabaseId")?,
            author: author_of(present(c, "author")?)?,
            editor: editor_of(c)?,
            body: required(c, "body", "a comment")?.to_string(),
            created_at: required(c, "createdAt", "a comment")?.to_string(),
        });
    }
    Ok(IssueData {
        title: required(issue, "title", "an issue")?.to_string(),
        body: required(issue, "body", "an issue")?.to_string(),
        updated_at: required(issue, "updatedAt", "an issue")?.to_string(),
        open: required(issue, "state", "an issue")? == "OPEN",
        author: author_of(present(issue, "author")?)?,
        editor: editor_of(issue)?,
        total_comments: issue["comments"]["totalCount"]
            .as_u64()
            .ok_or("GitHub answered an issue with no comment count")?,
        comments,
        assignees: assignees_of(issue)?,
        viewer_can_assign: issue["viewerCanAssign"]
            .as_bool()
            .ok_or("GitHub answered an issue with no viewerCanAssign")?,
    })
}

const PR: &str = "query($owner: String!, $name: String!, $number: Int!) { repository(owner: $owner, name: $name) { pullRequest(number: $number) { title body updatedAt state isDraft isCrossRepository baseRefName headRefName author { login __typename } } } }";

/// One pull request as it is now: what a judge is given of it. Its comments, reviews and diff are
/// not read. A field GitHub did not send is an error, as in `read_issue`.
pub(super) fn read_pr(gh: Gh, repo: &str, number: u64) -> Result<PrData, String> {
    let (owner, name) = repo.split_once('/').ok_or("not an owner/repo")?;
    let reply = graphql(
        gh,
        PR,
        &json!({ "owner": owner, "name": name, "number": number }),
    )?;
    let pr = &reply["data"]["repository"]["pullRequest"];
    if !pr.is_object() {
        return Err(format!("{repo}#{number} was not found"));
    }
    let what = "a pull request";
    let flag = |key: &str| {
        pr[key]
            .as_bool()
            .ok_or_else(|| format!("GitHub answered {what} with no {key}"))
    };
    Ok(PrData {
        title: required(pr, "title", what)?.to_string(),
        body: required(pr, "body", what)?.to_string(),
        updated_at: required(pr, "updatedAt", what)?.to_string(),
        open: required(pr, "state", what)? == "OPEN",
        draft: flag("isDraft")?,
        fork: flag("isCrossRepository")?,
        base: required(pr, "baseRefName", what)?.to_string(),
        head: required(pr, "headRefName", what)?.to_string(),
        author: author_of(present(pr, "author")?)?,
    })
}

/// Who `gh` is logged in as.
pub(super) fn viewer(gh: Gh) -> Result<String, String> {
    let run = gh(
        &["api", "--hostname", HOST, "user", "--jq", ".login"],
        None,
        deadline(),
    )?;
    if !run.ok {
        return Err(said(&run));
    }
    let login = run.stdout.trim();
    if login.is_empty() {
        return Err("gh answered no login".to_string());
    }
    Ok(login.to_string())
}

/// A login that may go into a path or a request body.
fn check_login(login: &str) -> Result<(), String> {
    if login.is_empty()
        || login.len() > 100
        || !login
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err(format!(
            "not a login a permission can be asked for: {login}"
        ));
    }
    Ok(())
}

/// What GitHub says of `login`'s access to `repo`.
fn permission_of(gh: Gh, repo: &str, login: &str) -> Result<Value, String> {
    check_login(login)?;
    let path = format!("repos/{repo}/collaborators/{login}/permission");
    let run = gh(&["api", "--hostname", HOST, &path], None, deadline())?;
    if !run.ok {
        return Err(said(&run));
    }
    serde_json::from_str(&run.stdout).map_err(|_| {
        format!("gh answered something that is not JSON for the permission of {login}")
    })
}

/// Whether `login` has write access to `repo` (`admin` or `write`; GitHub reports `maintain` as
/// `write`). The login goes into a path, so it is checked first.
pub(super) fn can_write(gh: Gh, repo: &str, login: &str) -> Result<bool, String> {
    let reply = permission_of(gh, repo, login)?;
    let permission = reply["permission"]
        .as_str()
        .ok_or_else(|| format!("GitHub named no permission for {login}"))?;
    Ok(matches!(permission, "admin" | "write"))
}

/// Add `login` to, or take it off, the issue's assignees through the endpoint that changes only
/// the account it names. `gh issue edit` reads the list and writes all of it back, which can erase
/// someone assigned in between.
fn change_assignee(
    gh: Gh,
    repo: &str,
    number: u64,
    login: &str,
    method: &str,
) -> Result<Vec<String>, String> {
    check_login(login)?;
    let path = format!("repos/{repo}/issues/{number}/assignees");
    let body = json!({ "assignees": [login] }).to_string();
    let run = gh(
        &[
            "api",
            "--hostname",
            HOST,
            "-X",
            method,
            &path,
            "--input",
            "-",
        ],
        Some(body.as_bytes()),
        deadline(),
    )?;
    if !run.ok {
        return Err(said(&run));
    }
    // The answer is the issue as it is after the change; GitHub can accept a change and not make
    // it, so what it lists is what counts.
    let reply: Value = serde_json::from_str(&run.stdout)
        .map_err(|_| "GitHub answered an assignee change with something that is not JSON")?;
    reply["assignees"]
        .as_array()
        .ok_or("GitHub answered an assignee change with no assignees list")?
        .iter()
        .map(|a| {
            a["login"]
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| "GitHub answered an assignee with no login".to_string())
        })
        .collect()
}

/// Assign the issue to `login`, the account `gh` is logged in as, and give the assignees the
/// answer lists. Whether it took is for the caller to weigh: the call can fail after it was
/// applied, or answer success and be ignored.
pub(super) fn assign(gh: Gh, repo: &str, number: u64, login: &str) -> Result<Vec<String>, String> {
    change_assignee(gh, repo, number, login, "POST")
}

/// Take `login` off the issue's assignees. Nobody else is touched, and it is not an error when
/// the login was not assigned. An answer that still lists the login is an error: the release did
/// not happen.
pub(super) fn unassign(gh: Gh, repo: &str, number: u64, login: &str) -> Result<(), String> {
    let left = change_assignee(gh, repo, number, login, "DELETE")?;
    if left.iter().any(|a| a.eq_ignore_ascii_case(login)) {
        return Err(format!("{login} is still assigned"));
    }
    Ok(())
}
