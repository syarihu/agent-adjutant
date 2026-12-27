//! How a procedure is cut into a core and sections, and how sections are selected.

use crate::kernel::prompts::*;

#[test]
fn an_unknown_procedure_names_the_known_ones() {
    let req = SkillRequest {
        session_program: None,
        name: "nope",
        arguments: "",
        section: None,
        agent: None,
        client_name: None,
        runner_dir: None,
    };
    let err = render_skill(&req).err().unwrap();
    assert_eq!(
        err,
        SkillError::NoSuchProcedure {
            name: "nope".to_string(),
            known: vec![
                "adj-hub",
                "adj-worker",
                "adj-report",
                "adj-review-hub",
                "adj-reviewer"
            ],
        }
    );
    assert_eq!(
        err.to_string(),
        "no such procedure: nope (adj-hub / adj-worker / adj-report / adj-review-hub / adj-reviewer)"
    );
}

/// Section identifiers must be well-formed lowercase kebab-case strings, unique within the procedure,
/// and not collide with reserved selectors ("core" and "all").
#[test]
fn section_ids_are_well_formed_unique_and_not_reserved() {
    for prompt in &PROMPTS {
        let (_, sections) = parts(prompt);
        if sections.is_empty() {
            continue;
        }
        let mut seen = std::collections::HashSet::new();
        for s in &sections {
            assert!(
                !s.id.is_empty(),
                "{}: section id cannot be empty",
                prompt.name
            );
            assert_ne!(
                s.id, "core",
                "{}: core is a reserved section id",
                prompt.name
            );
            assert_ne!(s.id, "all", "{}: all is a reserved section id", prompt.name);

            let mut chars = s.id.chars();
            let first = chars.next().unwrap();
            assert!(
                first.is_ascii_lowercase(),
                "{}: section id '{}' must start with a lowercase letter",
                prompt.name,
                s.id
            );
            for c in chars {
                assert!(
                    c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-',
                    "{}: section id '{}' contains invalid character '{}'",
                    prompt.name,
                    s.id,
                    c
                );
            }

            assert!(
                seen.insert(s.id),
                "{}: duplicate section id '{}'",
                prompt.name,
                s.id
            );
        }
    }
}

/// Cross-references to sections (`§id` and `§proc/id`) must resolve to existing sections,
/// and legacy numbered references (`§<digit>`) must not remain: an agent following a missing
/// or numeric reference has nowhere to go.
#[test]
fn section_cross_references_resolve_and_have_no_digits() {
    for prompt in &PROMPTS {
        let (_, sections) = parts(prompt);
        if sections.is_empty() {
            continue;
        }
        let known_ids: std::collections::HashSet<&str> = sections.iter().map(|s| s.id).collect();

        let text = prompt.raw_content;
        for (idx, _) in text.match_indices('§') {
            let after = &text[idx + '§'.len_utf8()..];
            assert!(
                !after.starts_with(|c: char| c.is_ascii_digit()),
                "{}: found § followed by digit: {:?}",
                prompt.name,
                &after[..after
                    .char_indices()
                    .take(10)
                    .last()
                    .map(|(i, c)| i + c.len_utf8())
                    .unwrap_or(after.len())]
            );

            let ref_str: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '/' || *c == '-')
                .collect();
            let trimmed_ref = ref_str.trim_end_matches(['.', ',', ')', ':', ';']);
            if trimmed_ref.is_empty() {
                continue;
            }

            if let Some((target_proc, target_id)) = trimmed_ref.split_once('/') {
                let target_prompt = find(target_proc).unwrap_or_else(|| {
                    panic!(
                        "{}: unknown procedure in reference §{}",
                        prompt.name, trimmed_ref
                    )
                });
                let (_, target_sections) = parts(target_prompt);
                let target_known: std::collections::HashSet<&str> =
                    target_sections.iter().map(|s| s.id).collect();
                assert!(
                    target_known.contains(target_id),
                    "{}: unresolved cross-procedure reference §{} (target procedure {} sections: {:?})",
                    prompt.name,
                    trimmed_ref,
                    target_proc,
                    target_known
                );
            } else {
                assert!(
                    known_ids.contains(trimmed_ref),
                    "{}: unresolved reference §{} (known sections: {:?})",
                    prompt.name,
                    trimmed_ref,
                    known_ids
                );
            }
        }
    }
}

/// The core must provide an index of triggers that reaches every section: an unreachable section
/// is dead text that an agent will never know to fetch.
#[test]
fn core_index_of_triggers_resolves_and_reaches_all_sections() {
    for prompt in &PROMPTS {
        let (core, sections) = parts(prompt);
        if sections.is_empty() {
            continue;
        }

        assert!(
            core.contains("## Index of triggers"),
            "{}: core is missing '## Index of triggers'",
            prompt.name
        );

        let index_start = core.find("## Index of triggers").unwrap();
        let index_text = &core[index_start..];

        let mut reached: std::collections::HashSet<&str> = std::collections::HashSet::new();
        let mut queue: std::collections::VecDeque<&str> = std::collections::VecDeque::new();

        // Extract section references from the index of triggers
        for (idx, _) in index_text.match_indices('§') {
            let after = &index_text[idx + '§'.len_utf8()..];
            let ref_str: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '/' || *c == '-')
                .collect();
            let trimmed_ref = ref_str.trim_end_matches(['.', ',', ')', ':', ';']);
            if !trimmed_ref.contains('/') && sections.iter().any(|s| s.id == trimmed_ref) {
                let s_id = sections.iter().find(|s| s.id == trimmed_ref).unwrap().id;
                if reached.insert(s_id) {
                    queue.push_back(s_id);
                }
            }
        }

        assert!(
            !reached.is_empty(),
            "{}: index of triggers contains no section references",
            prompt.name
        );

        // Follow reachability
        while let Some(curr_id) = queue.pop_front() {
            let section = sections.iter().find(|s| s.id == curr_id).unwrap();
            for (idx, _) in section.text.match_indices('§') {
                let after = &section.text[idx + '§'.len_utf8()..];
                let ref_str: String = after
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '/' || *c == '-')
                    .collect();
                let trimmed_ref = ref_str.trim_end_matches(['.', ',', ')', ':', ';']);
                if !trimmed_ref.contains('/') && sections.iter().any(|s| s.id == trimmed_ref) {
                    let s_id = sections.iter().find(|s| s.id == trimmed_ref).unwrap().id;
                    if reached.insert(s_id) {
                        queue.push_back(s_id);
                    }
                }
            }
        }

        let all_ids: std::collections::HashSet<&str> = sections.iter().map(|s| s.id).collect();
        let unreached: Vec<&str> = all_ids.difference(&reached).copied().collect();
        assert!(
            unreached.is_empty(),
            "{}: unreached sections: {:?}",
            prompt.name,
            unreached
        );
    }
}

/// The core is read whole every time a procedure is opened, so each procedure has a size limit
/// to keep always-on context small (the hub's core must fit in a single tool response).
#[test]
fn core_size_limits() {
    // A core is read whole every time; the hub's has to fit in one tool response.
    const LIMITS: [(&str, usize); 3] = [
        ("adj-hub", 33 * 1024),
        ("adj-worker", 13 * 1024),
        ("adj-report", 8 * 1024),
    ];

    for (name, limit) in LIMITS {
        let prompt = find(name).unwrap();
        let (_, sections) = parts(prompt);
        // Lose the markers and the core is the whole text, which the limit would only catch by luck.
        assert!(!sections.is_empty(), "{name} has no sections");
        let core_text = render_selection(prompt, "", Agent::Claude, &Selection::Core)
            .expect("failed to render core");
        let core_size = core_text.len();
        assert!(
            core_size <= limit,
            "{name} core size {core_size} exceeds limit {limit}"
        );
    }
}

/// Concatenating the core and every section in order must reconstruct the body without frontmatter
/// byte-for-byte, ensuring no text is lost or duplicated across the split.
#[test]
fn core_plus_all_sections_joined_equals_whole_body() {
    for prompt in &PROMPTS {
        let (_, body) = strip_frontmatter(prompt.raw_content);
        let (core, sections) = parts(prompt);
        let mut reconstructed = core.to_string();
        for s in &sections {
            reconstructed.push_str(s.text);
        }
        assert_eq!(
            reconstructed, body,
            "{}: core + all sections does not equal body",
            prompt.name
        );
    }
}

/// Procedures support selective fetching: omitting a section requests the core, "all" requests
/// the entire body, and comma-separated ids return the named sections in order. Unknown section
/// ids fail explicitly so typos do not silently drop instructions, and agent tailoring applies
/// to rendered selections.
#[test]
fn selection_behaviour() {
    let worker = find("adj-worker").unwrap();
    let (worker_core, _) = parts(worker);
    let (_, worker_body) = strip_frontmatter(worker.raw_content);

    // No section = core
    let sel_core = render_selection(worker, "", Agent::Claude, &Selection::Core).unwrap();
    assert_eq!(sel_core, tailor(worker_core.to_string(), Agent::Claude));
    assert!(!sel_core.contains("<!-- agent:"));

    // all = whole
    let sel_all = render_selection(worker, "", Agent::Claude, &Selection::All).unwrap();
    assert_eq!(sel_all, tailor(worker_body.to_string(), Agent::Claude));
    assert!(!sel_all.contains("<!-- agent:"));

    // ids in order
    let sel_ids = render_selection(
        worker,
        "",
        Agent::Claude,
        &Selection::Ids(vec!["pr", "done"]),
    )
    .unwrap();
    assert!(sel_ids.contains("## 5. Open a PR"));
    assert!(sel_ids.contains("## 9. Done: ask for cleanup"));
    let pr_idx = sel_ids.find("## 5. Open a PR").unwrap();
    let done_idx = sel_ids.find("## 9. Done: ask for cleanup").unwrap();
    assert!(pr_idx < done_idx);

    // unknown id -> NoSuchSection
    let err = render_selection(
        worker,
        "",
        Agent::Claude,
        &Selection::Ids(vec!["nonexistent"]),
    )
    .unwrap_err();
    assert!(matches!(err, SkillError::NoSuchSection { .. }));
    let err_msg = err.to_string();
    assert!(err_msg.contains("no such section of adj-worker: nonexistent (core / all /"));

    // a procedure with no markers: core == all == whole, an id is refused
    let review_hub = find("adj-review-hub").unwrap();
    let (_, rh_body) = strip_frontmatter(review_hub.raw_content);
    let rh_core = render_selection(review_hub, "", Agent::Claude, &Selection::Core).unwrap();
    let rh_all = render_selection(review_hub, "", Agent::Claude, &Selection::All).unwrap();
    assert_eq!(rh_core, tailor(rh_body.to_string(), Agent::Claude));
    assert_eq!(rh_all, rh_core);

    let rh_err =
        render_selection(review_hub, "", Agent::Claude, &Selection::Ids(vec!["nope"])).unwrap_err();
    assert_eq!(
        rh_err.to_string(),
        "adj-review-hub has no sections: use core or all"
    );
    // A list of nothing but commas is a mistake to report, not a quiet fall back to the core.
    assert!(matches!(
        render_selection(worker, "", Agent::Claude, &Selection::parse(Some(" , "))),
        Err(SkillError::NoSuchSection { .. })
    ));
    // What the refusal tells the caller to use has to work.
    let rh_listed = render_selection(
        review_hub,
        "",
        Agent::Claude,
        &Selection::Ids(vec!["core", "all"]),
    )
    .unwrap();
    assert!(rh_listed.contains(rh_core.trim_end()));

    // agy tailoring applies to a section (AskUserQuestion -> ask_question)
    let agy_gate = render_selection(worker, "", Agent::Agy, &Selection::Ids(vec!["gate"])).unwrap();
    assert!(!agy_gate.contains("AskUserQuestion"));
    assert!(agy_gate.contains("ask_question"));

    // $ARGUMENTS is replaced in the adj-report core
    let report = find("adj-report").unwrap();
    let report_core = render_selection(
        report,
        "CUSTOM_ARGUMENT_STRING",
        Agent::Claude,
        &Selection::Core,
    )
    .unwrap();
    assert!(report_core.contains("CUSTOM_ARGUMENT_STRING"));
    assert!(!report_core.contains("$ARGUMENTS"));
}

/// Fenced code blocks may contain text that resembles section markers; the parser must ignore
/// markers inside code blocks so examples do not split the procedure.
#[test]
fn markers_inside_fenced_blocks_are_not_section_starts() {
    let sample = "\
core start
```
<!-- section: fenced-fake -->
```
<!-- section: real-one -->
real section text
";
    let (core, sections) = parts_from_body(sample);
    assert_eq!(
        core,
        "core start\n```\n<!-- section: fenced-fake -->\n```\n"
    );
    assert_eq!(sections.len(), 1);
    assert_eq!(sections[0].id, "real-one");
    assert_eq!(
        sections[0].text,
        "<!-- section: real-one -->\nreal section text\n"
    );
}

/// A `~~~` fence is a fence too, and a ``` line inside it does not close it.
#[test]
fn markers_inside_tilde_fences_are_not_section_starts() {
    let sample = "\
core start
~~~
```
<!-- section: fenced-fake -->
~~~
<!-- section: real-one -->
real section text
";
    let (_, sections) = parts_from_body(sample);
    assert_eq!(
        sections.iter().map(|s| s.id).collect::<Vec<_>>(),
        ["real-one"]
    );
}
