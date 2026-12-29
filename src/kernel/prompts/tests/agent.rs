//! Which agent a text is for, and how the text is tailored to it.

use super::fixtures::*;
use crate::kernel::prompts::*;

#[test]
fn agent_resolves_from_explicit_argument() {
    assert_eq!(resolve_agent(Some("agy"), None, None), Agent::Agy);
    assert_eq!(resolve_agent(Some("antigravity"), None, None), Agent::Agy);
    assert_eq!(resolve_agent(Some("claude"), None, None), Agent::Claude);
    assert_eq!(
        resolve_agent(Some("claude-code"), None, None),
        Agent::Claude
    );
    assert_eq!(resolve_agent(Some("generic"), None, None), Agent::Generic);
}

/// A Codex session is recognised by its client name or its program, and only by those names.
#[test]
fn a_codex_client_or_program_resolves_to_the_generic_text() {
    assert_eq!(
        resolve_agent_with(None, None, Some("codex-mcp-client"), None),
        Agent::Generic
    );
    assert_eq!(
        resolve_agent_with(None, None, None, Some("codex")),
        Agent::Generic
    );
    for program in ["generic", "mine", "codex-wrapper"] {
        assert_eq!(
            resolve_agent_with(None, None, None, Some(program)),
            Agent::Claude,
            "{program}"
        );
    }
}

/// What was asked for wins, then `ADJUTANT_AGENT`, then the client, then the program.
#[test]
fn each_source_of_the_agent_wins_over_the_ones_after_it() {
    for (explicit, env, client, program, expected) in [
        (Some("claude"), Some("codex"), None, None, Agent::Claude),
        (
            None,
            Some("codex"),
            Some("claude-code"),
            None,
            Agent::Generic,
        ),
        (
            None,
            None,
            Some("claude-code"),
            Some("codex"),
            Agent::Claude,
        ),
        (
            None,
            Some("nonsense"),
            Some("codex-mcp-client"),
            None,
            Agent::Generic,
        ),
        (Some("claude"), None, None, Some("codex"), Agent::Claude),
    ] {
        assert_eq!(
            resolve_agent_with(explicit, env, client, program),
            expected,
            "{explicit:?} {env:?} {client:?} {program:?}"
        );
    }
}

/// The program of the session reading the procedure decides, when nothing else says.
#[test]
fn a_codex_session_program_is_given_the_generic_text() {
    let req = SkillRequest {
        session_program: Some("codex"),
        name: "adj-worker",
        arguments: "",
        section: None,
        agent: None,
        client_name: None,
        runner_dir: None,
    };
    assert_eq!(render_skill(&req).ok().unwrap().agent, Agent::Generic);
}

#[test]
fn agent_resolves_from_client_name_or_runner() {
    assert_eq!(
        resolve_agent(None, Some("antigravity-cli"), None),
        Agent::Agy
    );
    assert_eq!(
        resolve_agent(None, Some("claude-code"), None),
        Agent::Claude
    );
    assert_eq!(resolve_agent(None, None, Some("agy")), Agent::Agy);
    assert_eq!(resolve_agent(None, None, Some("claude")), Agent::Claude);
}

#[test]
fn procedures_are_tailored_for_agy() {
    for prompt in &PROMPTS {
        let claude_version = render_selection(prompt, "", Agent::Claude, &Selection::All).unwrap();
        let agy_version = render_selection(prompt, "", Agent::Agy, &Selection::All).unwrap();

        // If the prompt contained AskUserQuestion, the agy version replaces it with ask_question
        if claude_version.contains("AskUserQuestion") {
            assert!(
                !agy_version.contains("AskUserQuestion"),
                "{} still contains AskUserQuestion for agy",
                prompt.name
            );
            assert!(
                agy_version.contains("ask_question"),
                "{} does not contain ask_question for agy",
                prompt.name
            );
        }
    }
}

#[test]
fn an_agent_parse_refuses_is_refused() {
    for value in ["unknown", ""] {
        let req = SkillRequest {
            session_program: None,
            name: "adj-worker",
            arguments: "",
            section: None,
            agent: Some(value),
            client_name: None,
            runner_dir: None,
        };
        let err = render_skill(&req).err().unwrap();
        assert_eq!(err, SkillError::UnknownAgent(value.to_string()));
        assert_eq!(
            err.to_string(),
            format!("agent must be claude, agy, or generic: {value}")
        );
    }
}

#[test]
fn the_name_is_checked_before_the_agent() {
    let req = SkillRequest {
        session_program: None,
        name: "nope",
        arguments: "",
        section: None,
        agent: Some("unknown"),
        client_name: None,
        runner_dir: None,
    };
    assert!(matches!(
        render_skill(&req),
        Err(SkillError::NoSuchProcedure { .. })
    ));
}

#[test]
fn every_alias_agent_parse_takes_is_taken() {
    for (value, expected) in [
        ("codex", Agent::Generic),
        ("claude-code", Agent::Claude),
        ("antigravity", Agent::Agy),
        (" Claude ", Agent::Claude),
    ] {
        let req = SkillRequest {
            session_program: None,
            name: "adj-worker",
            arguments: "x",
            section: None,
            agent: Some(value),
            client_name: None,
            runner_dir: None,
        };
        let r = render_skill(&req).ok().unwrap();
        let prompt = find("adj-worker").unwrap();
        assert_eq!(r.agent, expected, "{value}");
        assert_eq!(r.name, "adj-worker");
        assert_eq!(r.description, description(prompt));
        assert_eq!(
            r.text,
            render_selection(prompt, "x", r.agent, &Selection::Core).unwrap(),
            "{value}"
        );
    }
}

#[test]
fn agent_blocks_are_well_formed_in_all_procedures() {
    for prompt in &PROMPTS {
        let (_, body) = strip_frontmatter(prompt.raw_content);
        let mut fence: Option<(char, usize)> = None;
        let mut active: Option<&str> = None;

        for (idx, line) in body.split_inclusive('\n').enumerate() {
            let line_no = idx + 1;
            if update_fence(&mut fence, line) || fence.is_some() {
                continue;
            }
            let stripped = line.trim_end_matches(['\r', '\n']);
            if stripped
                .strip_prefix("<!-- section: ")
                .and_then(|rest| rest.strip_suffix(" -->"))
                .is_some()
            {
                assert!(
                    active.is_none(),
                    "{}:{line_no}: section marker inside agent block {:?}",
                    prompt.name,
                    active
                );
            } else if let Some(target) = stripped
                .strip_prefix("<!-- agent: ")
                .and_then(|rest| rest.strip_suffix(" -->"))
            {
                assert!(
                    target
                        .split(',')
                        .all(|name| matches!(name.trim(), "claude" | "agy" | "generic")),
                    "{}:{line_no}: unknown agent block target {target:?}",
                    prompt.name
                );
                assert!(
                    active.is_none(),
                    "{}:{line_no}: nested agent block {target:?}",
                    prompt.name
                );
                active = Some(target);
            } else if stripped == "<!-- /agent -->" {
                assert!(
                    active.is_some(),
                    "{}:{line_no}: unmatched <!-- /agent -->",
                    prompt.name
                );
                active = None;
            }
        }
        assert!(active.is_none(), "{}: unclosed agent block", prompt.name);
    }
}

#[test]
fn filter_agent_blocks_ignores_fenced_code_blocks() {
    let sample = "\
before
```md
<!-- agent: agy -->
keep literally
<!-- /agent -->
```
<!-- agent: claude -->
claude only
<!-- /agent -->
<!-- agent: agy -->
agy only
<!-- /agent -->
after
";
    let for_claude = filter_agent_blocks(sample, Agent::Claude);
    assert!(for_claude.contains("<!-- agent: agy -->\nkeep literally\n<!-- /agent -->"));
    assert!(for_claude.contains("claude only"));
    assert!(!for_claude.contains("agy only"));

    let for_agy = filter_agent_blocks(sample, Agent::Agy);
    assert!(for_agy.contains("<!-- agent: agy -->\nkeep literally\n<!-- /agent -->"));
    assert!(!for_agy.contains("claude only"));
    assert!(for_agy.contains("agy only"));
}

/// One marker can serve the agents that share a wording.
#[test]
fn a_block_naming_several_agents_is_kept_for_each_and_dropped_for_the_rest() {
    let sample = "a\n<!-- agent: claude, agy -->\nshared\n<!-- /agent -->\nb\n";
    for agent in [Agent::Claude, Agent::Agy] {
        assert_eq!(filter_agent_blocks(sample, agent), "a\nshared\nb\n");
    }
    assert_eq!(filter_agent_blocks(sample, Agent::Generic), "a\nb\n");
}

/// The replacement says where the question is asked, once, also across a line wrap.
#[test]
fn the_question_tool_is_not_placed_in_this_tab_twice() {
    for (text, expected) in [
        (
            "ask `AskUserQuestion` now",
            "ask a question in this tab now",
        ),
        ("AskUserQuestion.", "a question in this tab."),
        (
            "with `AskUserQuestion` in this tab too",
            "with a question in this tab too",
        ),
        (
            "with `AskUserQuestion`\n  in this\n  tab, then",
            "with a question\n  in this\n  tab, then",
        ),
    ] {
        assert_eq!(tailor(text.to_string(), Agent::Generic), expected, "{text}");
    }
}

/// An agent without Claude Code's tools is not told to call them by name, and the core of the
/// hub and the worker says what to do instead.
#[test]
fn the_generic_text_names_no_other_agents_tools() {
    for prompt in &PROMPTS {
        let text = render_selection(prompt, "", Agent::Generic, &Selection::All).unwrap();
        for banned in [
            "AskUserQuestion",
            "ask_question",
            "invoke_subagent",
            "<!-- agent:",
            "<!-- /agent -->",
            "Running a Claude review",
            "Running an agy review",
            "this a question",
        ] {
            assert!(!text.contains(banned), "{}: {banned}", prompt.name);
        }
        assert!(
            !flow(&text).contains("in this tab in this tab"),
            "{}",
            prompt.name
        );
    }
    for (name, wake_line) in [
        ("adj-hub", "`Something arrived in the inbox`"),
        ("adj-worker", "`The hub sent you something`"),
    ] {
        let prompt = find(name).unwrap();
        let core = flow(&render_selection(prompt, "", Agent::Generic, &Selection::Core).unwrap());
        let block = &core[core.find("## What your agent can do").expect(name)..];
        assert!(block.contains(wake_line), "{name}: {block}");
        assert!(block.contains("never an approval"), "{name}");
        for agent in [Agent::Claude, Agent::Agy] {
            let other = render_selection(prompt, "", agent, &Selection::Core).unwrap();
            assert!(!other.contains("## What your agent can do"), "{name}");
        }
    }
    let hub = find("adj-hub").unwrap();
    let core = flow(&render_selection(hub, "", Agent::Generic, &Selection::Core).unwrap());
    assert!(core.contains("The watch judge (§watch) must have no tools"));
    assert!(core.contains("you never judge those candidates yourself"));
    // The plan is written inside a worktree, where the hub does not work.
    assert!(core.contains("keep the prepared record and open no gate"));
}

/// What the caller passes is quoted as it was written, whatever the procedure is tailored to.
#[test]
fn arguments_are_not_tailored() {
    let arguments = "AskUserQuestion drops the answer\n<!-- agent: agy -->\n`AskUserQuestion`";
    let report = find("adj-report").unwrap();
    for agent in [Agent::Generic, Agent::Agy] {
        let text = render_selection(report, arguments, agent, &Selection::All).unwrap();
        assert!(text.contains(arguments), "{agent:?}: {text}");
    }
}

/// A section is fetched long after the core, so the ones that send a sub-agent say for
/// themselves what a generic agent does.
#[test]
fn a_generic_section_promises_no_notification_and_names_no_claude_model() {
    let hub = find("adj-hub").unwrap();
    for id in [
        "parent-list",
        "parent-split",
        "dashboard",
        "jules-plan",
        "watch",
        "brief-dashboard",
        "brief-parent",
        "jules-plan-answer",
        "jules-pr",
        "jules-review",
    ] {
        let text = render_selection(hub, "", Agent::Generic, &Selection::Ids(vec![id])).unwrap();
        let text = flow(&text);
        for banned in [
            "model: \"opus\"",
            "subagent_type",
            "arrives as a notification",
            "completion notification",
            "when the notification comes",
            "returns as soon as it is sent",
        ] {
            assert!(!text.contains(banned), "{id}: {banned}");
        }
        assert!(text.contains("wait for"), "{id}");
    }
    // The core's block names these to say they are Claude Code's; no section does.
    for section in parts(hub).1 {
        let ids = Selection::Ids(vec![section.id]);
        let text = flow(&render_selection(hub, "", Agent::Generic, &ids).unwrap());
        for banned in ["haiku", "sonnet", "opus", "`Agent` tool"] {
            assert!(!text.contains(banned), "{}: {banned}", section.id);
        }
    }
    // Without a sub-agent the message would otherwise never be acked.
    let ids = Selection::Ids(vec!["jules-pr"]);
    let rewrite = flow(&render_selection(hub, "", Agent::Generic, &ids).unwrap());
    assert!(rewrite.contains("Only if you cannot start one, follow the instruction yourself"));
    let core = flow(&render_selection(hub, "", Agent::Generic, &Selection::Core).unwrap());
    assert!(!core.contains("completion arrives as a notification"));
    assert!(!core.contains("completion notification"));
}

#[test]
fn adj_worker_review_loop_is_tailored_for_agy_and_claude() {
    let worker = find("adj-worker").unwrap();
    let claude = render_selection(
        worker,
        "",
        Agent::Claude,
        &Selection::Ids(vec!["review-loop"]),
    )
    .unwrap();
    let agy =
        render_selection(worker, "", Agent::Agy, &Selection::Ids(vec!["review-loop"])).unwrap();
    let generic = render_selection(
        worker,
        "",
        Agent::Generic,
        &Selection::Ids(vec!["review-loop"]),
    )
    .unwrap();

    for (name, text) in [("claude", &claude), ("agy", &agy), ("generic", &generic)] {
        assert!(!text.contains("<!-- agent:"), "{name} leaked open marker");
        assert!(
            !text.contains("<!-- /agent -->"),
            "{name} leaked close marker"
        );
        assert!(text.contains("#### Running a codex review"), "{name}");
        assert!(
            text.contains("#### When `engine` is `agy` and there is a `command`"),
            "{name}"
        );
        assert!(text.contains("End of prompt: {random token}"), "{name}");
        assert!(text.contains("git write-tree"), "{name}");
        // The copies the snapshot makes stay out of the repository's object store.
        assert!(
            text.contains("GIT_OBJECT_DIRECTORY='{snap}/objects'"),
            "{name}"
        );
        assert!(text.contains("must / want / scope"), "{name}");
        assert!(text.contains("git status --short"), "{name}");
        assert!(
            text.contains("triage, sweep, the convergence check and the fixes stay with you"),
            "{name}"
        );
    }

    assert!(claude.contains("#### Running a Claude review"));
    assert!(claude.contains("adj review-engine --json --agent claude"));
    assert!(claude.contains("subagent_type: \"general-purpose\""));
    assert!(!claude.contains("invoke_subagent"));
    assert!(!claude.contains("#### Running an agy review"));

    assert!(!generic.contains("#### Running a Claude review"));
    assert!(!generic.contains("#### Running an agy review"));
    assert!(!generic.contains("invoke_subagent"));
    assert!(generic.contains("adj review-engine --json\n"));
    assert!(!generic.contains("--agent claude"));
    assert!(generic.contains("\"Your own agent\" is the one you are: for Codex"));
    // `adj review-engine` can answer that `codex` is not on PATH, which leaves no command to run.
    assert!(generic.contains("Codex when `codex exec` cannot be started or fails twice"));
    assert!(generic.contains("no independent review was run"));

    assert!(agy.contains("#### Running an agy review"));
    assert!(agy.contains("invoke_subagent"));
    assert!(agy.contains("`TypeName`: `\"research\"`"));
    assert!(agy.contains("`Workspace`:"));
    assert!(agy.contains("`Model`:"));
    assert!(agy.contains("adj review-engine --json --agent agy"));
    assert!(agy.contains("Do **not** start the `claude` command for self-review."));
    assert!(!agy.contains("#### Running a Claude review"));
    assert!(!agy.contains("subagent_type: \"general-purpose\""));

    let gate = render_selection(worker, "", Agent::Agy, &Selection::Ids(vec!["gate"])).unwrap();
    assert!(gate.contains("(`claude` / `agy` / `codex`)"));

    let agy_core = render_selection(worker, "", Agent::Agy, &Selection::Core).unwrap();
    assert!(agy_core.contains("invoke_subagent"));
    assert!(!agy_core.contains("<!-- agent:"));
}

#[test]
fn a_sessions_program_comes_before_the_configured_runner_and_after_what_is_asked_for() {
    let _sandbox = crate::testing::Sandbox::new(
        r#"{"repos": {}, "defaults": {"agentRunner": "claude {prompt}"}}"#,
    );
    let dir = tempfile::tempdir().unwrap();
    crate::testing::init_repo(dir.path(), "main");
    let agent = |agent: Option<&str>, client: Option<&str>, session: Option<&str>| {
        render_skill(&SkillRequest {
            name: "adj-worker",
            arguments: "",
            section: None,
            agent,
            client_name: client,
            session_program: session,
            runner_dir: Some(dir.path()),
        })
        .unwrap()
        .agent
    };
    assert_eq!(agent(None, None, Some("agy")), Agent::Agy);
    assert_eq!(agent(None, None, None), Agent::Claude);
    assert_eq!(agent(Some("claude"), None, Some("agy")), Agent::Claude);
    assert_eq!(agent(None, Some("claude-code"), Some("agy")), Agent::Claude);
}

#[test]
fn every_dialect_runs_a_named_reviewer_first_in_its_own_way() {
    let worker = find("adj-worker").unwrap();
    for (agent, start) in [
        (Agent::Claude, "`subagent_type`"),
        (Agent::Agy, "Start it with `invoke_subagent`"),
        (
            Agent::Generic,
            "whatever starts a sub-agent without your context",
        ),
    ] {
        let text =
            render_selection(worker, "", agent, &Selection::Ids(vec!["review-loop"])).unwrap();
        let step = text
            .find("0. `selfReview` is there → follow **Running the named skill or agent**")
            .unwrap_or_else(|| panic!("{agent:?} has no step 0"));
        let refusal = step + text[step..].find("1. `refusal` is there").unwrap();
        assert!(step < refusal, "{agent:?}");

        let section = &text[text.find("#### Running the named skill or agent").unwrap()
            ..text.find("#### Running a codex review").unwrap()];
        assert!(section.contains(start), "{agent:?}: {section}");
        assert!(
            section.contains("Change no files, and commit and push nothing."),
            "{agent:?}: {section}"
        );
        assert!(
            section
                .contains("leave out an argument that makes the skill fix files, commit or push."),
            "{agent:?}: {section}"
        );
        assert!(
            section.contains(
                "`args` win over the wish, and over nothing in \"What the reviewer is given\" or the rules below."
            ),
            "{agent:?}: {section}"
        );
        assert!(
            section
                .contains("- Whether, where and when to post is up to the skill or agent itself."),
            "{agent:?}: {section}"
        );
        assert!(
            section.contains("and commands the skill or agent runs to post as its own\ninstructions say are allowed"),
            "{agent:?}: {section}"
        );
        assert!(
            !section.contains("Commands that only read are allowed"),
            "{agent:?}: {section}"
        );
        assert!(
            !text.contains("**Report only**; reviewer must"),
            "{agent:?}: unconditional Report only in One round"
        );
        assert!(
            !section.contains("Post nothing anywhere"),
            "{agent:?}: {section}"
        );
        assert!(!section.contains("Report only"), "{agent:?}: {section}");
        assert!(!section.contains("post or fix"), "{agent:?}: {section}");
        for (other, theirs) in [
            (Agent::Claude, "`subagent_type`"),
            (Agent::Agy, "`invoke_subagent`"),
            (Agent::Generic, "whatever starts a sub-agent"),
        ] {
            if other != agent {
                assert!(!section.contains(theirs), "{agent:?}: {theirs}");
            }
        }
    }
}
