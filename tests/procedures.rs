//! The procedures: that what they name exists, and how they are rendered for each agent.

mod common;

use common::*;

#[test]
fn every_command_and_tool_the_procedures_name_actually_exists() {
    // The procedures are prose telling an agent which commands to run. Rename a subcommand
    // or a tool and nothing here stops compiling — the agent just gets an error at the one
    // moment it was supposed to be getting work done.
    // Sanitised like every other child, though a help dump reads neither config nor
    // environment: an exemption is a thing the next reader has to re-derive.
    let help = String::from_utf8(
        Command::new(BIN)
            .arg("--help")
            .hermetic()
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let subcommands: Vec<String> = help
        .lines()
        .skip_while(|l| !l.starts_with("Commands:"))
        .skip(1)
        .take_while(|l| !l.trim().is_empty())
        .filter_map(|l| l.split_whitespace().next().map(str::to_string))
        .collect();
    assert!(
        subcommands.len() > 10,
        "could not read the subcommand list: {help}"
    );

    let fixture = Fixture::new(QUIET);
    let listed = mcp(&fixture, &[request(1, "tools/list", serde_json::json!({}))]);
    let tools: Vec<String> = listed[0]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();

    let mut missing: Vec<String> = Vec::new();
    for name in [
        "adj-hub",
        "adj-worker",
        "adj-report",
        "adj-review-hub",
        "adj-reviewer",
    ] {
        let text =
            std::fs::read_to_string(format!("{}/commands/{name}.md", env!("CARGO_MANIFEST_DIR")))
                .unwrap();
        // Only backticked mentions: `adjutant work` is a reference, "adjutant sets" is prose.
        // Both names are checked, because the procedures use them interchangeably — and a
        // check that only knew the long one stopped covering the launcher the day it was
        // renamed, without failing.
        for quoted in text.split('`').skip(1).step_by(2) {
            let Some(rest) = quoted
                .strip_prefix("adjutant")
                .or_else(|| quoted.strip_prefix("adj"))
            else {
                continue;
            };
            let referenced = match rest.chars().next() {
                Some('_') => rest.trim_start_matches('_').to_string(),
                Some(' ') => rest.split_whitespace().next().unwrap_or("").to_string(),
                // `adjutant` alone is the tool's own name, not a reference to anything.
                _ => continue,
            };
            let known = match rest.starts_with('_') {
                true => tools.contains(&format!("adjutant_{referenced}")),
                false => subcommands.contains(&referenced),
            };
            if !known && !referenced.is_empty() {
                missing.push(format!("{name}.md: adjutant {referenced}"));
            }
        }
    }
    missing.sort();
    missing.dedup();
    assert!(
        missing.is_empty(),
        "the procedures name things that do not exist: {missing:#?}"
    );
}

#[test]
fn skill_formats_for_specified_agent() {
    let fixture = Fixture::new(QUIET);
    let claude = fixture.ok(&["skill", "adj-hub", "--agent", "claude"]);
    let agy = fixture.ok(&["skill", "adj-hub", "--agent", "agy"]);

    assert!(claude.contains("AskUserQuestion"));
    assert!(!agy.contains("AskUserQuestion"));
    assert!(agy.contains("ask_question"));
}

/// Whichever way a setup says it runs Codex, the procedure is the generic one.
#[test]
fn a_setup_that_runs_codex_is_given_the_generic_text() {
    const HEADING: &str = "## What your agent can do";
    for (config, name) in [
        (
            r#"{"repos": {}, "defaults": {"agentRunner": "codex {prompt}"}}"#,
            "adj-worker",
        ),
        (
            r#"{"repos": {}, "defaults": {"hubRunner": "codex {prompt}"}}"#,
            "adj-hub",
        ),
        (
            r#"{"repos": {}, "roles": {"worker": "codex"}}"#,
            "adj-worker",
        ),
        (r#"{"repos": {}, "roles": {"hub": "codex"}}"#, "adj-hub"),
    ] {
        let text = Fixture::new(config).ok(&["skill", name]);
        assert!(text.contains(HEADING), "{config}");
    }

    let fixture = Fixture::new(QUIET);
    assert!(!fixture.ok(&["skill", "adj-hub"]).contains(HEADING));
    let out = fixture
        .command(["skill", "adj-hub"])
        .env("ADJUTANT_AGENT", "codex")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains(HEADING));
}

#[test]
fn skill_rejects_unknown_agent() {
    let fixture = Fixture::new(QUIET);
    let out = fixture
        .command(["skill", "adj-hub", "--agent", "invalid-agent"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("invalid value 'invalid-agent'"));
}

#[test]
fn the_worker_asks_adj_which_engine_reviews() {
    let text = std::fs::read_to_string(format!(
        "{}/commands/adj-worker.md",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();

    let start = text.find("\n### Choosing the review engine").unwrap();
    let end = text.find("\n#### Running a codex review").unwrap();
    let section = &text[start..end];

    assert!(section.contains("adj review-engine --json"));
    assert!(section.contains("Running a codex review"));
    assert!(section.contains("Running a Claude review"));
    assert!(section.contains("message"));

    assert!(!section.contains("rate-limit-cache.json"));
    assert!(!section.contains("which codex"));
    assert!(!section.contains("five_hour"));
    assert!(!section.contains("seven_day"));
}

/// The worker decides between waiting on a person and leaving a record by rules written in
/// its procedure. Those rules name a flag and a field the binary has to accept, and the
/// examples are what a worker copies, so both are checked against the real command.
#[test]
fn the_worker_procedure_says_when_diff_and_verify_wait_and_its_examples_open() {
    let text = std::fs::read_to_string(format!(
        "{}/commands/adj-worker.md",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    for needle in [
        "\"wait\": false",
        "`stoppedBy`",
        "`round-limit`",
        "`verify-failed`",
        "`manual-check`",
        "`unsure`",
        "`stop-at`",
        "Stop at",
        "When Stop at lets the task run on",
        "`plan-only`",
        "`plan-then-run`",
        "`stoppedBy: [\"verify-failed\"]`",
        "`problem`",
        "`goal`",
        "`steps`",
        "`sections`",
        "`quick`",
        "`task`",
        "\"task\"",
    ] {
        assert!(text.contains(needle), "adj-worker.md does not say {needle}");
    }

    // Every section that carries an unconditional rule about what waits points at the one table
    // for Stop at `none`, so the exception is not lost where a worker is reading.
    let section = |id: &str| {
        let start = text.find(&format!("<!-- section: {id} -->")).unwrap();
        let rest = &text[start + 1..];
        &text[start..start + 1 + rest.find("<!-- section:").unwrap_or(rest.len())]
    };
    for id in [
        "plan",
        "wait-or-record",
        "review-loop",
        "verify",
        "gate-answer",
    ] {
        assert!(
            section(id).contains("`none`"),
            "§{id} does not say what Stop at `none` changes"
        );
    }
    assert!(
        !text.contains("always waits, whatever Stop at says"),
        "adj-worker.md still says a plan always waits"
    );
    let core = &text[..text.find("<!-- section:").unwrap()];
    assert!(core.contains("## When Stop at lets the task run on"));
    assert!(core.contains("(`plan` / `diff` / `all` / `none` / `plan-only` / `plan-then-run`)"));
    // `plan-then-run` is read by time, with no rule that would let a resumed worker implement
    // an unapproved plan.
    let flat = core.split_whitespace().collect::<Vec<_>>().join(" ");
    for needle in [
        "Until that approval it is `plan-only`",
        "after it `none`",
        "plan and open-questions rows from `plan-only`, the others from `none`",
        "a resumed session finds the approval first, §checkpoint",
    ] {
        assert!(flat.contains(needle), "the core does not say: {needle}");
    }
    // `plan-only` is a column of the table, and every section that branches on `none` names it.
    assert!(core.contains("| Where | With `none` | With `plan-only` |"));
    assert!(
        section("pr").contains("add `--draft` when the config's `draftPr` is true"),
        "§pr does not open the PR as a draft by draftPr without createPr"
    );
    assert!(core.contains("the one plan approval covers them"));
    assert!(
        section("tools").contains("with `plan-only` or `plan-then-run` too, the reading and its alternatives go in the plan gate's `decided` / `unsure`"),
        "§tools still asks the open questions separately under plan-only"
    );
    assert!(core.contains("Neither offer nor run it: the PR stays as `draftPr` made it"));
    for id in [
        "plan",
        "self-review",
        "verify",
        "pr",
        "review-comments",
        "wait-or-record",
        "review-loop",
    ] {
        assert!(
            section(id).contains("`plan-only`"),
            "§{id} does not say what Stop at `plan-only` changes"
        );
    }
    for id in [
        "plan",
        "self-review",
        "verify",
        "pr",
        "review-comments",
        "wait-or-record",
        "review-loop",
        "checkpoint",
    ] {
        assert!(
            section(id).contains("`plan-then-run`"),
            "§{id} does not say what Stop at `plan-then-run` changes"
        );
    }

    // Every `adj gate open` example, opened as written. serde drops a key it does not know,
    // so a misspelt field would open without complaint and vanish; each key has to come back.
    let fixture = Fixture::new(QUIET);
    let mut opened = 0;
    let mut rest = text.as_str();
    while let Some(start) = rest.find("adj gate open --json <<'JSON'\n") {
        let body = &rest[start..];
        let body = &body[body.find('\n').unwrap() + 1..];
        let end = body
            .find("\nJSON\n")
            .expect("an example without its JSON terminator");
        let mut example: serde_json::Value = serde_json::from_str(&body[..end])
            .unwrap_or_else(|e| panic!("an example is not JSON: {e}\n{}", &body[..end]));
        rest = &body[end..];

        example["worktree"] = serde_json::json!(fixture.repo.to_str().unwrap());
        let file = fixture.repo.join("gate.json");
        std::fs::write(&file, example.to_string()).unwrap();
        let out = fixture.json(&["gate", "open", "--file", file.to_str().unwrap(), "--json"]);
        for key in example.as_object().unwrap().keys() {
            assert!(
                out["gate"].get(key).is_some(),
                "the example's {key} did not survive being opened: {out}"
            );
        }
        opened += 1;
    }
    assert!(opened >= 5, "found only {opened} gate examples");
}

#[test]
fn every_flag_in_the_parent_hub_forward_command_exists() {
    let help = String::from_utf8(
        Command::new(BIN)
            .args(["task", "add", "--help"])
            .hermetic()
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();

    let text = std::fs::read_to_string(format!(
        "{}/commands/adj-hub.md",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();

    let heading = "\n### A key that is not one of your children";
    let start = text
        .find(heading)
        .unwrap_or_else(|| panic!("missing {heading} in commands/adj-hub.md"));
    let rest = &text[start + heading.len()..];
    let end = match (rest.find("\n### "), rest.find("\n## ")) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => rest.len(),
    };
    let step = &rest[..end];

    let code_start = step
        .find("```bash\n")
        .expect("missing bash code block in child check step");
    let code_body = &step[code_start + 8..];
    let code_end = code_body
        .find("\n```")
        .expect("unterminated code block in child check step");
    let code = &code_body[..code_end];

    let add_line = code
        .lines()
        .find(|l| l.contains("adj task add"))
        .expect("missing adj task add line in code block");

    let flags: Vec<&str> = add_line
        .split_whitespace()
        .filter(|token| token.starts_with("--"))
        .collect();
    assert!(!flags.is_empty(), "expected --flags in line: {add_line}");

    for flag in flags {
        assert!(
            help.lines()
                .any(|line| line.split_whitespace().next() == Some(flag)),
            "flag `{flag}` from forward command not found in `adj task add --help`:\n{help}"
        );
    }
}

#[test]
fn skill_section_cli_and_mcp() {
    let fixture = Fixture::new(QUIET);
    let core = fixture.ok(&["skill", "adj-worker"]);
    assert!(core.contains("## Index of triggers"));
    assert!(!core.contains("## 5. Open a PR"));

    let pr = fixture.ok(&["skill", "adj-worker", "--section", "pr"]);
    assert!(pr.contains("## 5. Open a PR"));
    assert!(!pr.contains("## 1. Plan"));

    let both = fixture.ok(&["skill", "adj-worker", "--section", "pr,done"]);
    assert!(both.contains("## 5. Open a PR"));
    assert!(both.contains("## 9. Done: ask for cleanup"));
    let pr_idx = both.find("## 5. Open a PR").unwrap();
    let done_idx = both.find("## 9. Done: ask for cleanup").unwrap();
    assert!(pr_idx < done_idx);

    let all = fixture.ok(&["skill", "adj-worker", "--section", "all"]);
    assert!(all.contains("## Index of triggers"));
    assert!(all.contains("## 5. Open a PR"));
    assert!(all.contains("## 9. Done: ask for cleanup"));

    let err = fixture
        .command(["skill", "adj-worker", "--section", "nope"])
        .output()
        .unwrap();
    assert!(!err.status.success());
    let stderr = String::from_utf8_lossy(&err.stderr);
    assert!(stderr.contains("no such section of adj-worker: nope"));
    assert!(stderr.contains("core / all / plan / tools / implement"));

    let replies = mcp(
        &fixture,
        &[
            request(
                1,
                "tools/call",
                serde_json::json!({
                    "name": "adjutant_skill",
                    "arguments": {
                        "name": "adj-worker",
                        "section": "pr",
                    }
                }),
            ),
            request(
                2,
                "prompts/get",
                serde_json::json!({
                    "name": "adj-worker",
                    "arguments": {
                        "section": "pr",
                    }
                }),
            ),
        ],
    );
    assert_eq!(replies.len(), 2, "{replies:#?}");

    let tool_call_res: serde_json::Value =
        serde_json::from_str(replies[0]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let tool_text = tool_call_res["content"].as_str().unwrap();
    assert!(tool_text.contains("## 5. Open a PR"));
    assert!(!tool_text.contains("## 1. Plan"));
    let sections = tool_call_res["sections"].as_array().unwrap();
    assert!(sections.contains(&serde_json::json!("pr")));

    let prompt_get_res = &replies[1]["result"];
    let prompt_text = prompt_get_res["messages"][0]["content"]["text"]
        .as_str()
        .unwrap();
    assert!(prompt_text.contains("## 5. Open a PR"));
    assert!(!prompt_text.contains("## 1. Plan"));
}

/// Both dialects read the answer in one order, and have the two routes it can lead to.
#[test]
fn both_dialects_read_a_refusal_then_a_command_then_the_engine() {
    let fixture = Fixture::new(QUIET);
    for (agent, own) in [("claude", "Claude review"), ("agy", "agy review")] {
        let out = fixture
            .command([
                "skill",
                "adj-worker",
                "--agent",
                agent,
                "--section",
                "review-loop",
            ])
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        let start = text.find("### Choosing the review engine").unwrap();
        let section = &text[start..];
        let at = |needle: &str| {
            section
                .find(needle)
                .unwrap_or_else(|| panic!("{agent} does not say {needle}"))
        };
        assert!(at("1. `refusal`") < at("2. `command`"));
        assert!(at("2. `command`") < at("3. `engine"));
        assert!(section.contains("#### Running a review command"));
        assert!(section.contains("( set -o pipefail; {command} ) < '{prompt file}'"));
        // The subsection alone: the sections after it name the reviews too.
        let refused = &section[at("#### When no review can be run")..];
        let end = refused[1..].find("\n#").map_or(refused.len(), |i| i + 1);
        assert!(refused[..end].contains(own), "{agent}: {own}");
        assert!(
            refused[..end].contains("belong to the reviewer that did not run"),
            "{agent}"
        );
        // An agent that is none of the named kinds is told what to do too.
        if agent == "claude" {
            let said = refused[..end]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            for needle in [
                "An agent of another kind uses a fresh sub-agent",
                "no independent review was run",
            ] {
                assert!(said.contains(needle), "{needle}");
            }
        }
    }
}

/// The worker's check that a review changed nothing, run as the procedure prints it.
#[test]
fn the_snapshot_around_a_review_sees_edits_and_leaves_the_repository_alone() {
    let fixture = Fixture::new(QUIET);
    let out = fixture
        .command(["skill", "adj-worker", "--section", "review-loop"])
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    let line = text
        .lines()
        .find(|line| line.contains("git write-tree"))
        .unwrap();

    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let snap = dir.path().join("snap");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&snap).unwrap();
    let run = |program: &str, args: &[&str]| {
        let mut cmd = std::process::Command::new(program);
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_COMMON_DIR",
            "GIT_INDEX_FILE",
        ] {
            cmd.env_remove(name);
        }
        cmd.args(args).current_dir(&repo).output().unwrap()
    };
    let git = |args: &[&str]| {
        let out = run("git", args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    let script = line.replace("{snap}", snap.to_str().unwrap());
    let snapshot = || {
        let out = run("bash", &["-c", &script]);
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };

    git(&["init", "-q"]);
    std::fs::write(repo.join("a.txt"), "one\n").unwrap();
    git(&["add", "."]);
    std::fs::write(repo.join("a.txt"), "two\n").unwrap();
    std::fs::write(repo.join("an untracked file"), "secret\n").unwrap();
    let index = std::fs::read(repo.join(".git/index")).unwrap();

    let before = snapshot();
    assert_eq!(before, snapshot());
    // Changed already, so `git status` alone would look the same.
    std::fs::write(repo.join("a.txt"), "six\n").unwrap();
    let edited = snapshot();
    assert_ne!(before, edited);
    assert_eq!(index, std::fs::read(repo.join(".git/index")).unwrap());
    let blob = git(&["hash-object", "an untracked file"]);
    assert!(!run("git", &["cat-file", "-e", &blob]).status.success());

    git(&["add", "a.txt"]);
    assert_ne!(edited, snapshot());
    // A step that fails is not an answer.
    std::fs::remove_file(repo.join(".git/index")).unwrap();
    assert!(!run("bash", &["-c", &script]).status.success());
}

/// Prose wraps, so whitespace is collapsed before anything is looked for.
fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The collapsed text under `heading`, up to the next heading.
fn body(agent: &str, text: &str, heading: &str) -> String {
    let start = text
        .find(&format!("\n{heading}\n"))
        .unwrap_or_else(|| panic!("{agent} has no {heading}"))
        + 1;
    let rest = &text[start + heading.len()..];
    collapse(&rest[..rest.find("\n#").unwrap_or(rest.len())])
}

/// What the reviewer is given is listed once, and every route to a review refers to that list.
#[test]
fn every_reviewer_is_given_the_one_list() {
    const NAME: &str = "What the reviewer is given";
    let fixture = Fixture::new(QUIET);
    for (agent, own) in [
        ("claude", Some("#### Running a Claude review")),
        ("agy", Some("#### Running an agy review")),
        ("generic", None),
    ] {
        let render =
            |id: &str| fixture.ok(&["skill", "adj-worker", "--agent", agent, "--section", id]);
        let text = render("review-loop");
        let body = |heading: &str| body(agent, &text, heading);

        let list = body(&format!("### {NAME}"));
        for needle in [
            "diff against the merge base",
            "untracked files (what is in them",
            "false-positive list",
            "latest round",
            "acceptance criteria",
            "base ref",
            "`reviewEffort`",
            "`docs/review-checklist.md`",
        ] {
            assert!(list.contains(needle), "{agent}: {needle}");
        }

        let mut reviewers = vec![
            "#### Running the named skill or agent",
            "#### Running a codex review",
            "#### Running a review command",
        ];
        reviewers.extend(own);
        // For agy this is one line that names the subsection to follow.
        if agent != "agy" {
            reviewers.push("#### When no review can be run");
        }
        for heading in reviewers {
            assert!(body(heading).contains(NAME), "{agent}: {heading}");
        }

        let called = collapse(&render("self-review"));
        assert!(called.contains(NAME), "{agent}");
        assert!(!called.contains("only the diff"), "{agent}");
    }
}

/// Without `--untracked-files=all` a wholly new directory is listed as one line, so the files in it
/// can be left out of the review.
#[test]
fn every_collection_of_untracked_files_lists_each_file() {
    const COMMAND: &str = "`git status --short --untracked-files=all`";
    let fixture = Fixture::new(QUIET);
    for agent in ["claude", "agy", "generic"] {
        let text = fixture.ok(&[
            "skill",
            "adj-worker",
            "--agent",
            agent,
            "--section",
            "review-loop",
        ]);
        assert!(!collapse(&text).contains("`git status --short`"), "{agent}");

        // codex and agy also check the worktree with the command, so the words before it are
        // looked for too.
        let mut collections = vec![
            ("### Collecting what to review", "`??` lines of"),
            ("#### Running a codex review", "lists them with"),
            ("#### Running a review command", "the untracked files from"),
        ];
        if agent == "agy" {
            collections.push(("#### Running an agy review", "any untracked files from"));
        }
        for (heading, before) in collections {
            let needle = format!("{before} {COMMAND}");
            assert!(
                body(agent, &text, heading).contains(&needle),
                "{agent}: {heading}"
            );
        }
    }
}
