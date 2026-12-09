//! What GitHub says about a watched repository's issues, and the two things the watch writes
//! there (a claim comment and an assignee), through `gh`.
//!
//! Every `gh` call goes through one runner argument, so the tests answer without a network.
//! Nothing a person or a stranger wrote is spliced into a GraphQL document or an argument: the
//! search query and every number travel as GraphQL variables in a body on stdin, and a comment
//! travels on stdin as well.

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
        return Err(format!("gh answered {:?}", run.stdout.trim()));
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

/// One open issue a search found.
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

/// The open issues of `repo` that `query` finds, oldest first, numbers and times only.
/// Whatever the query says, a result of another repository is dropped.
pub(super) fn search(gh: Gh, repo: &str, query: &str) -> Result<Search, String> {
    let q = format!("repo:{repo} is:issue is:open sort:created-asc {query}");
    let mut found: Vec<Found> = Vec::new();
    let mut cursor = Value::Null;
    let mut truncated = false;
    let mut seen = 0u64;
    let mut reported = 0u64;
    for page in 1..=SEARCH_PAGES {
        let reply = graphql(gh, SEARCH, &json!({ "q": q, "cursor": cursor }))?;
        let search = &reply["data"]["search"];
        let nodes = search["nodes"]
            .as_array()
            .ok_or("GitHub answered a search with no results list")?;
        seen += nodes.len() as u64;
        reported = search["issueCount"]
            .as_u64()
            .ok_or("GitHub answered a search with no issueCount")?;
        for node in nodes {
            // A node that is not an issue is `{}`.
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

const ISSUE: &str = "query($owner: String!, $name: String!, $number: Int!) { repository(owner: $owner, name: $name) { issue(number: $number) { title body updatedAt state lastEditedAt author { login __typename } editor { login __typename } comments(first: 100) { totalCount nodes { fullDatabaseId author { login __typename } editor { login __typename } lastEditedAt body createdAt } } } } }";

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

/// One issue as it is now: its text, who wrote and last edited it, and its first 100 comments.
/// A field the checks need that GitHub did not send is an error, never a default.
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

/// Whether `login` has write access to `repo` (`admin` or `write`; GitHub reports `maintain` as
/// `write`). The login goes into a path, so it is checked first.
pub(super) fn can_write(gh: Gh, repo: &str, login: &str) -> Result<bool, String> {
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
    let path = format!("repos/{repo}/collaborators/{login}/permission");
    let run = gh(&["api", "--hostname", HOST, &path], None, deadline())?;
    if !run.ok {
        return Err(said(&run));
    }
    let reply: Value = serde_json::from_str(&run.stdout).map_err(|_| {
        format!(
            "gh answered {:?} for the permission of {login}",
            run.stdout.trim()
        )
    })?;
    let permission = reply["permission"]
        .as_str()
        .ok_or_else(|| format!("GitHub named no permission for {login}"))?;
    Ok(matches!(permission, "admin" | "write"))
}

/// Post `body` as a comment on the issue. The text goes on stdin.
pub(super) fn post_comment(gh: Gh, repo: &str, number: u64, body: &str) -> Result<(), String> {
    let number = number.to_string();
    let run = gh(
        &[
            "issue",
            "comment",
            &number,
            "-R",
            &format!("{HOST}/{repo}"),
            "--body-file",
            "-",
        ],
        Some(body.as_bytes()),
        deadline(),
    )?;
    if run.ok { Ok(()) } else { Err(said(&run)) }
}

/// Assign the issue to whoever `gh` is logged in as.
pub(super) fn assign_me(gh: Gh, repo: &str, number: u64) -> Result<(), String> {
    let number = number.to_string();
    let run = gh(
        &[
            "issue",
            "edit",
            &number,
            "-R",
            &format!("{HOST}/{repo}"),
            "--add-assignee",
            "@me",
        ],
        None,
        deadline(),
    )?;
    if run.ok { Ok(()) } else { Err(said(&run)) }
}
