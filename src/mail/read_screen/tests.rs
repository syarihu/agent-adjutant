use super::*;
use crate::infra::terminal::Hook;
use std::time::Duration;
// ── reading a pane before waking it ──────────────────────────────

/// A capture as `tmux_capture_script` prints it, from a real one kept in `src/fixtures`.
fn fixture(name: &str) -> &'static str {
    match name {
        "claude-idle" => include_str!("../../fixtures/panes/claude-idle.txt"),
        "claude-idle-after-turn" => include_str!("../../fixtures/panes/claude-idle-after-turn.txt"),
        "claude-typing" => include_str!("../../fixtures/panes/claude-typing.txt"),
        "claude-working" => include_str!("../../fixtures/panes/claude-working.txt"),
        "claude-working-tool" => include_str!("../../fixtures/panes/claude-working-tool.txt"),
        "claude-working-typed" => include_str!("../../fixtures/panes/claude-working-typed.txt"),
        "claude-question" => include_str!("../../fixtures/panes/claude-question.txt"),
        "claude-permission" => include_str!("../../fixtures/panes/claude-permission.txt"),
        "claude-menu" => include_str!("../../fixtures/panes/claude-menu.txt"),
        "claude-354-menu" => include_str!("../../fixtures/panes/claude-354-menu.txt"),
        "claude-354-narrow-menu" => {
            include_str!("../../fixtures/panes/claude-354-narrow-menu.txt")
        }
        "claude-narrow-working" => include_str!("../../fixtures/panes/claude-narrow-working.txt"),
        "claude-narrow-working-streaming" => {
            include_str!("../../fixtures/panes/claude-narrow-working-streaming.txt")
        }
        "claude-narrow-idle" => include_str!("../../fixtures/panes/claude-narrow-idle.txt"),
        "claude-325-idle" => include_str!("../../fixtures/panes/claude-325-idle.txt"),
        "claude-325-working" => include_str!("../../fixtures/panes/claude-325-working.txt"),
        "claude-325-transcript" => include_str!("../../fixtures/panes/claude-325-transcript.txt"),
        "claude-325-narrow-transcript" => {
            include_str!("../../fixtures/panes/claude-325-narrow-transcript.txt")
        }
        "claude-325-agents2-idle" => {
            include_str!("../../fixtures/panes/claude-325-agents2-idle.txt")
        }
        "claude-325-agents3-working" => {
            include_str!("../../fixtures/panes/claude-325-agents3-working.txt")
        }
        "claude-325-agents3-idle" => {
            include_str!("../../fixtures/panes/claude-325-agents3-idle.txt")
        }
        "claude-325-narrow-agents3-idle" => {
            include_str!("../../fixtures/panes/claude-325-narrow-agents3-idle.txt")
        }
        "claude-325-idle-quotes-footer" => {
            include_str!("../../fixtures/panes/claude-325-idle-quotes-footer.txt")
        }
        "claude-325-idle-quotes-spinner" => {
            include_str!("../../fixtures/panes/claude-325-idle-quotes-spinner.txt")
        }
        "claude-325-working-queued" => {
            include_str!("../../fixtures/panes/claude-325-working-queued.txt")
        }
        "claude-325-working-todos" => {
            include_str!("../../fixtures/panes/claude-325-working-todos.txt")
        }
        "claude-358-example-cmd" => {
            include_str!("../../fixtures/panes/claude-358-example-cmd.txt")
        }
        "claude-358-suggestion" => {
            include_str!("../../fixtures/panes/claude-358-suggestion.txt")
        }
        "claude-358-suggestion-narrow" => {
            include_str!("../../fixtures/panes/claude-358-suggestion-narrow.txt")
        }
        "agy-idle" => include_str!("../../fixtures/panes/agy-idle.txt"),
        "agy-idle-after-turn" => include_str!("../../fixtures/panes/agy-idle-after-turn.txt"),
        "agy-idle-auto-hint" => include_str!("../../fixtures/panes/agy-idle-auto-hint.txt"),
        "agy-idle-after-turn-auto-hint" => {
            include_str!("../../fixtures/panes/agy-idle-after-turn-auto-hint.txt")
        }
        "agy-narrow-idle-auto-hint" => {
            include_str!("../../fixtures/panes/agy-narrow-idle-auto-hint.txt")
        }
        "agy-typing" => include_str!("../../fixtures/panes/agy-typing.txt"),
        "agy-working" => include_str!("../../fixtures/panes/agy-working.txt"),
        "agy-working-typed" => include_str!("../../fixtures/panes/agy-working-typed.txt"),
        "agy-question" => include_str!("../../fixtures/panes/agy-question.txt"),
        "agy-permission" => include_str!("../../fixtures/panes/agy-permission.txt"),
        "agy-menu" => include_str!("../../fixtures/panes/agy-menu.txt"),
        other => panic!("no fixture called {other}"),
    }
}

const FIXTURES: &[(Agent, &str, PaneState)] = &[
    (Agent::Claude, "claude-idle", PaneState::Idle),
    (Agent::Claude, "claude-idle-after-turn", PaneState::Idle),
    (Agent::Claude, "claude-typing", PaneState::Typing),
    (Agent::Claude, "claude-working", PaneState::Working),
    (Agent::Claude, "claude-working-tool", PaneState::Working),
    (Agent::Claude, "claude-working-typed", PaneState::Typing),
    (Agent::Claude, "claude-question", PaneState::Asking),
    (Agent::Claude, "claude-permission", PaneState::Asking),
    (Agent::Claude, "claude-menu", PaneState::Asking),
    (Agent::Claude, "claude-354-menu", PaneState::Asking),
    (Agent::Claude, "claude-354-narrow-menu", PaneState::Asking),
    (Agent::Claude, "claude-358-example-cmd", PaneState::Idle),
    (Agent::Claude, "claude-358-suggestion", PaneState::Idle),
    (
        Agent::Claude,
        "claude-358-suggestion-narrow",
        PaneState::Idle,
    ),
    (Agent::Claude, "claude-narrow-working", PaneState::Working),
    (
        Agent::Claude,
        "claude-narrow-working-streaming",
        PaneState::Working,
    ),
    (Agent::Claude, "claude-narrow-idle", PaneState::Idle),
    (Agent::Claude, "claude-325-idle", PaneState::Idle),
    (Agent::Claude, "claude-325-working", PaneState::Working),
    (
        Agent::Claude,
        "claude-325-transcript",
        PaneState::Transcript,
    ),
    (
        Agent::Claude,
        "claude-325-narrow-transcript",
        PaneState::Transcript,
    ),
    (Agent::Claude, "claude-325-agents2-idle", PaneState::Idle),
    (
        Agent::Claude,
        "claude-325-agents3-working",
        PaneState::Working,
    ),
    (Agent::Claude, "claude-325-agents3-idle", PaneState::Idle),
    (
        Agent::Claude,
        "claude-325-narrow-agents3-idle",
        PaneState::Idle,
    ),
    (
        Agent::Claude,
        "claude-325-idle-quotes-footer",
        PaneState::Idle,
    ),
    (
        Agent::Claude,
        "claude-325-idle-quotes-spinner",
        PaneState::Idle,
    ),
    (
        Agent::Claude,
        "claude-325-working-queued",
        PaneState::Working,
    ),
    (
        Agent::Claude,
        "claude-325-working-todos",
        PaneState::Working,
    ),
    (Agent::Agy, "agy-idle", PaneState::Idle),
    (Agent::Agy, "agy-idle-after-turn", PaneState::Idle),
    (Agent::Agy, "agy-idle-auto-hint", PaneState::Idle),
    (Agent::Agy, "agy-idle-after-turn-auto-hint", PaneState::Idle),
    (Agent::Agy, "agy-narrow-idle-auto-hint", PaneState::Idle),
    (Agent::Agy, "agy-typing", PaneState::Typing),
    (Agent::Agy, "agy-working", PaneState::Working),
    (Agent::Agy, "agy-working-typed", PaneState::Typing),
    (Agent::Agy, "agy-question", PaneState::Asking),
    (Agent::Agy, "agy-permission", PaneState::Asking),
    (Agent::Agy, "agy-menu", PaneState::Asking),
];

#[test]
fn every_captured_screen_reads_as_what_it_was() {
    for (agent, name, expected) in FIXTURES {
        let screen = parse_pane_screen(fixture(name));
        assert_eq!(pane_state(*agent, &screen), *expected, "{name}");
    }
}

#[test]
fn prompt_reading_from_captured_screens() {
    let claude_perm = parse_pane_screen(fixture("claude-permission"));
    let p = pane_prompt(Agent::Claude, &claude_perm).expect("claude permission prompt");
    assert_eq!(p.kind, PromptKind::Permission);
    assert_eq!(p.question.as_deref(), Some("Do you want to proceed?"));
    assert!(p.detail.iter().any(|d| d.contains("touch probe.txt")));
    assert_eq!(p.options.len(), 4);
    assert_eq!(
        p.options.iter().map(|o| o.key.as_str()).collect::<Vec<_>>(),
        vec!["1", "2", "3", "4"]
    );

    let claude_quest = parse_pane_screen(fixture("claude-question"));
    let p = pane_prompt(Agent::Claude, &claude_quest).expect("claude question prompt");
    assert_eq!(p.kind, PromptKind::Choice);
    assert_eq!(p.question.as_deref(), Some("Which tea do you prefer?"));
    assert_eq!(p.options.len(), 2);
    assert_eq!(p.options[0].key, "1");
    assert_eq!(p.options[1].key, "2");

    let agy_perm = parse_pane_screen(fixture("agy-permission"));
    let p = pane_prompt(Agent::Agy, &agy_perm).expect("agy permission prompt");
    assert_eq!(p.kind, PromptKind::Permission);
    assert_eq!(p.question.as_deref(), Some("Run this command?"));
    assert!(p.detail.iter().any(|d| d.contains("touch probe.txt")));
    assert_eq!(p.options.len(), 4);
    assert_eq!(
        p.options.iter().map(|o| o.key.as_str()).collect::<Vec<_>>(),
        vec!["1", "2", "3", "4"]
    );

    let agy_quest = parse_pane_screen(fixture("agy-question"));
    let p = pane_prompt(Agent::Agy, &agy_quest).expect("agy question prompt");
    assert_eq!(p.kind, PromptKind::Choice);
    assert_eq!(
        p.question.as_deref(),
        Some("Question 1/1: Which tea do you prefer: green or black tea?")
    );
    assert_eq!(p.options.len(), 2);
    assert_eq!(p.options[0].key, "1");
    assert_eq!(p.options[1].key, "2");

    // Menus (trust dialogs) return None.
    assert!(pane_prompt(Agent::Claude, &parse_pane_screen(fixture("claude-menu"))).is_none());
    assert!(
        pane_prompt(
            Agent::Claude,
            &parse_pane_screen(fixture("claude-354-menu"))
        )
        .is_none()
    );
    assert!(
        pane_prompt(
            Agent::Claude,
            &parse_pane_screen(fixture("claude-354-narrow-menu"))
        )
        .is_none()
    );
    assert!(pane_prompt(Agent::Agy, &parse_pane_screen(fixture("agy-menu"))).is_none());

    // Idle and working screens return None.
    for (agent, name, expected) in FIXTURES {
        if *expected != PaneState::Asking {
            let screen = parse_pane_screen(fixture(name));
            assert!(pane_prompt(*agent, &screen).is_none(), "{name}");
        }
    }
}

#[test]
fn a_list_with_an_option_numbered_ten_offers_no_answer() {
    // `10` would be typed as two keys, and the first alone answers option 1.
    let mut text = String::from("Pick one?\n");
    for n in 1..=10 {
        text.push_str(&format!(
            "{} {n}. Option {n}\n",
            if n == 1 { "❯" } else { " " }
        ));
    }
    text.push_str("\nEnter to select · ↑/↓ to navigate · Esc to cancel");
    let screen = PaneScreen {
        text,
        in_mode: false,
        cursor_x: 0,
        cursor_y: 0,
    };
    let prompt = pane_prompt(Agent::Claude, &screen).expect("still a question");
    assert_eq!(prompt.question.as_deref(), Some("Pick one?"));
    assert!(prompt.options.is_empty(), "{prompt:?}");
}

#[test]
fn a_long_run_of_digits_is_not_an_option_number() {
    let screen = PaneScreen {
        text: "Pick one?\n❯ 18446744073709551615. One\n  2. Two\n\nEnter to select · Esc to cancel"
            .to_string(),
        in_mode: false,
        cursor_x: 0,
        cursor_y: 0,
    };
    // Read without overflowing, and the list is cut short there.
    let prompt = pane_prompt(Agent::Claude, &screen).expect("still a question");
    assert!(prompt.options.is_empty(), "{prompt:?}");
}

#[test]
fn prompt_fingerprint_and_refusals() {
    let screen = parse_pane_screen(fixture("claude-permission"));
    let p1 = pane_prompt(Agent::Claude, &screen).unwrap();
    let p2 = pane_prompt(Agent::Claude, &screen).unwrap();
    assert_eq!(p1.id, p2.id);

    // Pointer moved gives a different id.
    let moved_text = screen
        .text
        .replace(" ❯ 1. Yes\n   2. Yes", "   1. Yes\n ❯ 2. Yes");
    let moved_screen = PaneScreen {
        text: moved_text,
        ..screen.clone()
    };
    let p_moved = pane_prompt(Agent::Claude, &moved_screen).unwrap();
    assert_ne!(p1.id, p_moved.id);

    // Cut-off screen (drop lines above option 2 so numbering starts at 2).
    let lines: Vec<&str> = screen.text.lines().collect();
    let opt2_idx = lines.iter().position(|l| l.contains("2. Yes")).unwrap();
    let cutoff_text = lines[opt2_idx..].join("\n");
    let cutoff_screen = PaneScreen {
        text: cutoff_text,
        ..screen.clone()
    };
    let p_cutoff = pane_prompt(Agent::Claude, &cutoff_screen).unwrap();
    assert!(p_cutoff.options.is_empty());

    // Cut-off screen (drop question line and lines above option 1).
    let opt1_idx = lines.iter().position(|l| l.contains("1. Yes")).unwrap();
    let cutoff_text2 = lines[opt1_idx..].join("\n");
    let cutoff_screen2 = PaneScreen {
        text: cutoff_text2,
        ..screen.clone()
    };
    let p_cutoff2 = pane_prompt(Agent::Claude, &cutoff_screen2).unwrap();
    assert!(p_cutoff2.options.is_empty());

    // prompt_answerable checks.
    let q_screen = parse_pane_screen(fixture("claude-question"));
    let q_prompt = pane_prompt(Agent::Claude, &q_screen).unwrap();

    assert!(prompt_answerable(Agent::Claude, &q_screen, &q_prompt.id, "1").is_ok());
    assert!(prompt_answerable(Agent::Claude, &q_screen, &q_prompt.id, "2").is_ok());
    // "3" is "Type something." so not among options.
    assert_eq!(
        prompt_answerable(Agent::Claude, &q_screen, &q_prompt.id, "3"),
        Err(PromptRefusal::NotAnOption)
    );
    // Stale id gives Gone.
    assert_eq!(
        prompt_answerable(Agent::Claude, &q_screen, "stale_id", "1"),
        Err(PromptRefusal::Gone)
    );
    // Unreadable prompt gives Unreadable.
    assert_eq!(
        prompt_answerable(Agent::Claude, &cutoff_screen, &p_cutoff.id, "2"),
        Err(PromptRefusal::Unreadable)
    );
}

#[test]
fn the_trust_dialog_is_read_with_its_directory_and_where_the_pointer_is() {
    let claude = parse_pane_screen(fixture("claude-menu"));
    assert_eq!(
        trust_dialog(Agent::Claude, &claude),
        Some(TrustDialog {
            dir: "/home/user/project".to_string(),
            spellings: vec!["/home/user/project".to_string()],
            yes_pointed: false
        })
    );
    let agy = parse_pane_screen(fixture("agy-menu"));
    assert_eq!(
        trust_dialog(Agent::Agy, &agy),
        Some(TrustDialog {
            dir: "/home/user/project".to_string(),
            spellings: vec!["/home/user/project".to_string()],
            yes_pointed: true
        })
    );
    // Each agent's dialog is read by its own wording, and a generic agent's is not read.
    assert_eq!(trust_dialog(Agent::Agy, &claude), None);
    assert_eq!(trust_dialog(Agent::Generic, &claude), None);

    let claude_354 = parse_pane_screen(fixture("claude-354-menu"));
    assert_eq!(
        trust_dialog(Agent::Claude, &claude_354),
        Some(TrustDialog {
            dir: "/private/tmp/review/acme+widget+1".to_string(),
            spellings: vec!["/private/tmp/review/acme+widget+1".to_string()],
            yes_pointed: false
        })
    );
    assert_eq!(trust_dialog(Agent::Agy, &claude_354), None);
    assert_eq!(trust_dialog(Agent::Generic, &claude_354), None);

    let claude_354_yes = parse_pane_screen(&fixture("claude-354-menu").replace(
        " ❯ No, exit\n   Yes, I trust this folder",
        "   No, exit\n ❯ Yes, I trust this folder",
    ));
    assert_eq!(
        trust_dialog(Agent::Claude, &claude_354_yes).map(|d| d.yes_pointed),
        Some(true)
    );

    let claude_354_narrow = parse_pane_screen(fixture("claude-354-narrow-menu"));
    assert_eq!(
        trust_dialog(Agent::Claude, &claude_354_narrow),
        Some(TrustDialog {
            dir: "/private/tmp/review/acme+widget+1".to_string(),
            spellings: vec![
                "/private/tmp/review/acme+widget+1".to_string(),
                "/private/tmp/review/acm e+widget+1".to_string(),
            ],
            yes_pointed: false
        })
    );
    assert_eq!(trust_dialog(Agent::Agy, &claude_354_narrow), None);
    assert_eq!(trust_dialog(Agent::Generic, &claude_354_narrow), None);
}

#[test]
fn no_other_captured_screen_is_a_trust_dialog() {
    for (agent, name, _) in FIXTURES {
        if name.ends_with("-menu") {
            continue;
        }
        let screen = parse_pane_screen(fixture(name));
        assert_eq!(trust_dialog(*agent, &screen), None, "{name}");
    }
}

#[test]
fn the_trust_dialog_reads_the_same_through_escapes() {
    for (agent, name) in [
        (Agent::Claude, "claude-menu"),
        (Agent::Claude, "claude-354-menu"),
        (Agent::Claude, "claude-354-narrow-menu"),
        (Agent::Agy, "agy-menu"),
    ] {
        let plain = parse_pane_screen(fixture(name));
        let escaped = PaneScreen {
            text: plain
                .text
                .lines()
                .map(|l| format!("\x1b[1m{l}\x1b[0m"))
                .collect::<Vec<_>>()
                .join("\n"),
            ..plain.clone()
        };
        assert_eq!(
            trust_dialog(agent, &escaped),
            trust_dialog(agent, &plain),
            "{name}"
        );
    }
}

#[test]
fn a_wrapped_path_is_put_back_together() {
    let text = fixture("claude-menu").replace(
        "/home/user/project",
        "/home/user/a-rather-long-direc\n tory-name",
    );
    assert_eq!(
        trust_dialog(Agent::Claude, &parse_pane_screen(&text)).map(|d| d.dir),
        Some("/home/user/a-rather-long-directory-name".to_string())
    );
}

#[test]
fn a_question_wrapped_over_two_lines_is_still_the_dialog() {
    let text = fixture("claude-menu").replace(
        "Is this a project you created or one you trust",
        "Is this a project you cre\n ated or one you trust",
    );
    assert!(trust_dialog(Agent::Claude, &parse_pane_screen(&text)).is_some());
}

#[test]
fn a_wrapped_path_stands_for_every_way_its_breaks_can_be_read() {
    let text = fixture("claude-menu").replace("/home/user/project", "/x/a\n b\n c");
    let dialog = trust_dialog(Agent::Claude, &parse_pane_screen(&text)).unwrap();
    assert_eq!(dialog.dir, "/x/abc");
    let mut spellings = dialog.spellings;
    spellings.sort();
    assert_eq!(spellings, ["/x/a b c", "/x/a bc", "/x/ab c", "/x/abc"]);

    let narrow = fixture("claude-354-narrow-menu").replace(
        " │ /private/tmp/review/acm\n │ e+widget+1",
        " │ /x/a\n │ b\n │ c",
    );
    let dialog = trust_dialog(Agent::Claude, &parse_pane_screen(&narrow)).unwrap();
    assert_eq!(dialog.dir, "/x/abc");
    let mut spellings = dialog.spellings;
    spellings.sort();
    assert_eq!(spellings, ["/x/a b c", "/x/a bc", "/x/ab c", "/x/abc"]);
}

#[test]
fn a_path_over_more_than_four_rows_is_not_read() {
    let four = fixture("claude-menu").replace("/home/user/project", "/a\n b\n c\n d");
    assert!(trust_dialog(Agent::Claude, &parse_pane_screen(&four)).is_some());
    let five = fixture("claude-menu").replace("/home/user/project", "/a\n b\n c\n d\n e");
    assert_eq!(trust_dialog(Agent::Claude, &parse_pane_screen(&five)), None);

    let four_new = fixture("claude-354-narrow-menu").replace(
        " │ /private/tmp/review/acm\n │ e+widget+1",
        " │ /a\n │ b\n │ c\n │ d",
    );
    assert!(trust_dialog(Agent::Claude, &parse_pane_screen(&four_new)).is_some());
    let five_new = fixture("claude-354-narrow-menu").replace(
        " │ /private/tmp/review/acm\n │ e+widget+1",
        " │ /a\n │ b\n │ c\n │ d\n │ e",
    );
    assert_eq!(
        trust_dialog(Agent::Claude, &parse_pane_screen(&five_new)),
        None
    );
}

#[test]
fn a_dialog_that_names_no_directory_is_not_one_to_answer() {
    let text = fixture("claude-menu").replace("Accessing workspace:", "Somewhere:");
    assert_eq!(trust_dialog(Agent::Claude, &parse_pane_screen(&text)), None);

    let no_dir = fixture("claude-354-menu").replace(" /private/tmp/review/acme+widget+1\n", "");
    assert_eq!(
        trust_dialog(Agent::Claude, &parse_pane_screen(&no_dir)),
        None
    );
}

#[test]
fn a_new_trust_dialog_whose_path_contains_the_legacy_question_is_still_read() {
    let dir = "/tmp/Is this a project you created or one you trust/review/o+r+1";
    let text = fixture("claude-354-menu").replace("/private/tmp/review/acme+widget+1", dir);
    assert_eq!(
        trust_dialog(Agent::Claude, &parse_pane_screen(&text)),
        Some(TrustDialog {
            dir: dir.to_string(),
            spellings: vec![dir.to_string()],
            yes_pointed: false,
        })
    );
}

#[test]
fn a_new_trust_dialog_with_bad_path_bars_is_not_read() {
    for bad in [
        " │ /private/tmp/review/acm\n e+widget+1",
        " │/private/tmp/review/acm\n │e+widget+1",
        " │ /private/tmp/review/acm\n │ ",
    ] {
        let text = fixture("claude-354-narrow-menu")
            .replace(" │ /private/tmp/review/acm\n │ e+widget+1", bad);
        assert_eq!(
            trust_dialog(Agent::Claude, &parse_pane_screen(&text)),
            None,
            "{bad:?}"
        );
    }
}

#[test]
fn a_conversation_quoting_the_new_trust_dialog_is_not_one() {
    let dialog_body = fixture("claude-354-menu")
        .split_once(PANE_META_SEPARATOR)
        .unwrap()
        .0;

    // Verbatim quote above a live idle input box.
    let with_box = format!("{dialog_body}\n{}", fixture("claude-idle"));
    assert_eq!(
        trust_dialog(Agent::Claude, &parse_pane_screen(&with_box)),
        None
    );

    // Verbatim quote inside the ctrl+o transcript view (no input box).
    let in_transcript = format!("{dialog_body}\n{}", fixture("claude-325-transcript"));
    assert_eq!(
        trust_dialog(Agent::Claude, &parse_pane_screen(&in_transcript)),
        None
    );

    // Only the question and directory (no warning, options, or footer).
    assert_eq!(
        trust_dialog(
            Agent::Claude,
            &screen_of(&[
                " Trust this folder?",
                "",
                " /private/tmp/review/acme+widget+1"
            ])
        ),
        None
    );

    // Question embedded in a prose sentence.
    let prose_q =
        fixture("claude-354-menu").replace(" Trust this folder?", " It showed: Trust this folder?");
    assert_eq!(
        trust_dialog(Agent::Claude, &parse_pane_screen(&prose_q)),
        None
    );

    // Trailing reply text after the dialog's footer, with or without a blank line, even without
    // an input box.
    for sep in ["\n", ""] {
        let with_after =
            format!("{dialog_body}{sep}That is what it printed.\n{PANE_META_SEPARATOR}\n0\t0\t0\n");
        assert_eq!(
            trust_dialog(Agent::Claude, &parse_pane_screen(&with_after)),
            None,
            "{sep:?}"
        );
    }

    // Missing warning line.
    let no_warn = fixture("claude-354-menu").replace(
        " Files here can run code without asking. Learn more\n\n",
        "",
    );
    assert_eq!(
        trust_dialog(Agent::Claude, &parse_pane_screen(&no_warn)),
        None
    );

    // Missing option, neither pointed, or both pointed.
    for bad_opts in [
        " ❯ No, exit",
        "   No, exit\n   Yes, I trust this folder",
        " ❯ No, exit\n ❯ Yes, I trust this folder",
        " ❯ Yes, I trust this folder\n   No, exit",
    ] {
        let text = fixture("claude-354-menu")
            .replace(" ❯ No, exit\n   Yes, I trust this folder", bad_opts);
        assert_eq!(
            trust_dialog(Agent::Claude, &parse_pane_screen(&text)),
            None,
            "{bad_opts:?}"
        );
    }

    // Missing footer.
    let no_footer = fixture("claude-354-menu").replace("\n enter to confirm · esc to cancel", "");
    assert_eq!(
        trust_dialog(Agent::Claude, &parse_pane_screen(&no_footer)),
        None
    );
}

#[test]
fn a_capture_carries_escapes_on_every_line_and_reads_the_same() {
    // The fixtures keep escapes only where the placeholder needs them; a real capture
    // has them everywhere.
    for (agent, name, expected) in FIXTURES {
        let mut screen = parse_pane_screen(fixture(name));
        screen.text = screen
            .text
            .lines()
            .map(|l| format!("\x1b[38;5;244m{l}\x1b[0m"))
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(pane_state(*agent, &screen), *expected, "{name}");
    }
}

#[test]
fn a_suggestion_in_an_empty_box_is_not_typed_text() {
    // Claude fills an empty box with a suggestion, drawn faint. Read as text it would
    // make every fresh session look like somebody was typing.
    let screen = parse_pane_screen(fixture("claude-idle"));
    assert!(screen.text.contains("Try \""), "{}", screen.text);
    assert_eq!(pane_state(Agent::Claude, &screen), PaneState::Idle);
    // The same words, not faint, are typed text.
    let mut typed = screen.clone();
    typed.text = typed.text.replace("\x1b[2m", "");
    assert_eq!(pane_state(Agent::Claude, &typed), PaneState::Typing);
}

#[test]
fn claude_358_suggestions_and_example_commands_read_idle_and_typed_text_stays_typing() {
    for name in [
        "claude-358-suggestion",
        "claude-358-example-cmd",
        "claude-358-suggestion-narrow",
    ] {
        let screen = parse_pane_screen(fixture(name));
        assert_eq!(
            pane_state(Agent::Claude, &screen),
            PaneState::Idle,
            "{name}"
        );
        // The same text without faint styling is typed text.
        let mut typed = screen.clone();
        typed.text = typed.text.replace("\x1b[0;2m", "\x1b[0m");
        assert_eq!(
            pane_state(Agent::Claude, &typed),
            PaneState::Typing,
            "{name} without faint"
        );
    }

    let rule = "─".repeat(40);
    let make = |input_rows: &[&str]| {
        let mut rows: Vec<&str> = Vec::new();
        rows.push("⏺ Done.");
        rows.push(&rule);
        let cursor_y = rows.len() as u32;
        rows.extend_from_slice(input_rows);
        rows.push(&rule);
        rows.push(MODE);
        PaneScreen {
            text: rows.join("\n"),
            in_mode: false,
            cursor_x: 2,
            cursor_y,
        }
    };

    // Earlier all-faint wrapped suggestion (both repeating \x1b[2m and carrying SGR state).
    assert_eq!(
        pane_state(
            Agent::Claude,
            &make(&[
                "\x1b[39m❯\u{a0}\x1b[2mAdd a test for",
                "\x1b[2man empty file too\x1b[0m",
            ])
        ),
        PaneState::Idle
    );
    assert_eq!(
        pane_state(
            Agent::Claude,
            &make(&[
                "\x1b[39m❯\u{a0}\x1b[2mAdd a test for",
                "an empty file too\x1b[0m",
            ])
        ),
        PaneState::Idle
    );

    // 2.1.358 wrapped suggestion (reverse first char, faint across the rest of the box).
    assert_eq!(
        pane_state(
            Agent::Claude,
            &make(&[
                "\x1b[39m❯\u{a0}\x1b[7mA\x1b[0;2mdd a test for",
                "\x1b[2man empty file too\x1b[0m",
            ])
        ),
        PaneState::Idle
    );
    assert_eq!(
        pane_state(
            Agent::Claude,
            &make(&[
                "\x1b[39m❯\u{a0}\x1b[7mA\x1b[0;2mdd a test for",
                "an empty file too\x1b[0m",
            ])
        ),
        PaneState::Idle
    );

    // A suggestion-like first row followed by non-faint typed text stays Typing.
    assert_eq!(
        pane_state(
            Agent::Claude,
            &make(&[
                "\x1b[39m❯\u{a0}\x1b[7mA\x1b[0;2mdd a test for",
                "\x1b[0mreal text",
            ])
        ),
        PaneState::Typing
    );
    assert_eq!(
        pane_state(
            Agent::Claude,
            &make(&["\x1b[39m❯\u{a0}\x1b[2mfaint start", "\x1b[0mreal text"])
        ),
        PaneState::Typing
    );

    // User-typed text always stays Typing regardless of cursor position, length, or wrapping.
    for (label, rows) in [
        (
            "single char under cursor",
            &["\x1b[39m❯\u{a0}\x1b[7mA\x1b[0m"][..],
        ),
        (
            "cursor on first char",
            &["\x1b[39m❯\u{a0}\x1b[7mA\x1b[0mdd a test"][..],
        ),
        (
            "cursor in middle",
            &["\x1b[39m❯\u{a0}A\x1b[7md\x1b[0md a test"][..],
        ),
        (
            "cursor at end",
            &["\x1b[39m❯\u{a0}Add a test\x1b[7m \x1b[0m"][..],
        ),
        (
            "multiline with reverse first char",
            &["\x1b[39m❯\u{a0}\x1b[7mA\x1b[0m", "bcd"][..],
        ),
        (
            "multiline plain text",
            &["\x1b[39m❯\u{a0}first line", "second line"][..],
        ),
        (
            "reverse across first two chars",
            &["\x1b[39m❯\u{a0}\x1b[7mAb\x1b[0;2mcd\x1b[0m"][..],
        ),
    ] {
        assert_eq!(
            pane_state(Agent::Claude, &make(rows)),
            PaneState::Typing,
            "{label}"
        );
    }

    // Wake safety: a suggestion does not satisfy shows_typed_line, and the typed wake line does.
    let wake_line = "The hub sent you something";
    let suggested = parse_pane_screen(fixture("claude-358-suggestion"));
    assert!(!shows_typed_line(Agent::Claude, &suggested, wake_line));
    let after_wake = make(&["\x1b[39m❯\u{a0}The hub sent you something\x1b[7m \x1b[0m"]);
    assert!(shows_typed_line(Agent::Claude, &after_wake, wake_line));
    let suggestion_with_wake =
        make(&["\x1b[39m❯\u{a0}Add a test for an empty file tooThe hub sent you something"]);
    assert!(!shows_typed_line(
        Agent::Claude,
        &suggestion_with_wake,
        wake_line
    ));
    let faint_suggestion_with_wake = make(&[
        "\x1b[39m❯\u{a0}\x1b[7mA\x1b[0;2mdd a test for",
        "\x1b[0mThe hub sent you something",
    ]);
    assert!(!shows_typed_line(
        Agent::Claude,
        &faint_suggestion_with_wake,
        wake_line
    ));
}

// ── the last line of output ──────────────────────────────────────

#[test]
fn the_last_line_is_the_one_above_the_input_box() {
    let last = |agent, name| last_output_line(agent, &parse_pane_screen(fixture(name)));
    // Not the box, its border, the prompt or the footer under it; and not the effort level
    // the agent draws at the right of the row above the box.
    assert_eq!(
        last(Agent::Claude, "claude-idle-after-turn").as_deref(),
        Some("✻ Brewed for 3s · done 2:20")
    );
    // Nor the tip it shows under the spinner, or the hint about the terminal it is in.
    assert_eq!(
        last(Agent::Claude, "claude-working").as_deref(),
        Some("✻ Pondering… (3s · thinking)")
    );
    assert_eq!(
        last(Agent::Claude, "claude-working-tool").as_deref(),
        Some("✻ Pondering… (5s · ↓ 264 tokens · thought for 2s)")
    );
    // In a narrow pane the footer is cut and the box's top border carries the session's name.
    assert_eq!(
        last(Agent::Claude, "claude-narrow-working").as_deref(),
        Some("✢ Bootstrapping… (4s · thinking)")
    );
    assert_eq!(
        last(Agent::Claude, "claude-narrow-working-streaming").as_deref(),
        Some("tmux focus-events off · add 'set -g focus-event…")
    );
    assert_eq!(
        last(Agent::Claude, "claude-narrow-idle").as_deref(),
        Some("✻ Cogitated for 48s · done 13:44")
    );
    assert_eq!(
        last(Agent::Agy, "agy-working").as_deref(),
        Some("⡿  Generating...")
    );
    assert_eq!(
        last(Agent::Agy, "agy-idle-after-turn").as_deref(),
        Some("rustic appeal, and universally restorative, comforting charm.")
    );
}

/// The streaming fixture with its footer's `esc to i…` swapped for `footer`.
fn narrow_streaming_with_footer(footer: &str) -> PaneScreen {
    let text = fixture("claude-narrow-working-streaming");
    assert!(text.contains("esc to i…"));
    parse_pane_screen(&text.replace("esc to i…", footer))
}

#[test]
fn a_cut_running_footer_is_working_and_a_cut_idle_one_is_not() {
    let state = |screen: &PaneScreen| pane_state(Agent::Claude, screen);
    for footer in [
        "esc to interrupt…",
        "esc to interru…",
        "esc to i…",
        "esc to …",
        "esc to…",
        "esc t…",
        "esc …",
        "esc…",
    ] {
        assert_eq!(
            state(&narrow_streaming_with_footer(footer)),
            PaneState::Working,
            "{footer}"
        );
    }
    // Too short to tell from a cut `← for agents`, or from nothing.
    for footer in ["← for ag…", "← for …", "←…", "e…"] {
        assert_eq!(
            state(&narrow_streaming_with_footer(footer)),
            PaneState::Idle,
            "{footer}"
        );
    }
    // No `·` at all: the mode alone.
    let text = fixture("claude-narrow-working-streaming").replace(" · esc to i…", "");
    assert_eq!(state(&parse_pane_screen(&text)), PaneState::Idle);
    // Without the mode glyph the words are only a line of text.
    let text = fixture("claude-narrow-working-streaming").replace(
        "⏵⏵ don't ask on (shift+tab to cycle) · esc to i…",
        "esc to i…",
    );
    assert_eq!(state(&parse_pane_screen(&text)), PaneState::Idle);
}

#[test]
fn a_session_name_in_the_top_border_is_still_the_box() {
    // A name wide enough to leave no dashes before it (the trailing ` ─` stays).
    let label = "adjutant-read-octo-org+octo-repository+1234";
    for name in ["claude-narrow-idle", "claude-narrow-working-streaming"] {
        let text = fixture(name);
        assert!(text.contains(label), "{name}");
        let text = text.lines().map(|l| {
            if l.contains(label) {
                " adjutant-read-octo-org+octo-repo… ─".to_string()
            } else {
                l.to_string()
            }
        });
        let screen = parse_pane_screen(&text.collect::<Vec<_>>().join("\n"));
        let expected = if name.ends_with("idle") {
            PaneState::Idle
        } else {
            PaneState::Working
        };
        assert_eq!(pane_state(Agent::Claude, &screen), expected, "{name}");
    }
    // A transcript line that ends so, with no prompt line after it, is not a box.
    let rule = "─".repeat(40);
    let text = format!("some text ─\nmore text\n{rule}\n❯\n{rule}\n");
    let screen = parse_pane_screen(&format!("{text}{PANE_META_SEPARATOR}\n0\t0\t0\n"));
    let lines: Vec<Line> = screen
        .text
        .lines()
        .map(|l| Line {
            plain: l.to_string(),
            raw: l.to_string(),
        })
        .collect();
    assert_eq!(input_box(Agent::Claude, &lines).map(|b| b.top), Some(2));
    let text = format!("some text ─\n{rule}\n");
    let screen = parse_pane_screen(&format!("{text}{PANE_META_SEPARATOR}\n0\t0\t0\n"));
    assert_eq!(pane_state(Agent::Claude, &screen), PaneState::Unknown);
}

/// A screen of just `lines`, as a capture of it would read.
fn screen_of(lines: &[&str]) -> PaneScreen {
    parse_pane_screen(&format!(
        "{}\n{PANE_META_SEPARATOR}\n0\t0\t0\n",
        lines.join("\n")
    ))
}

#[test]
fn a_running_footer_without_a_box_is_working() {
    let running = "  ⏵⏵ don't ask on (shift+tab to cycle) · esc to i…";
    let idle = "  ⏵⏵ don't ask on (shift+tab to cycle) · ← for ag…";
    assert_eq!(
        pane_state(Agent::Claude, &screen_of(&["some output", "", running])),
        PaneState::Working
    );
    assert_eq!(
        pane_state(Agent::Claude, &screen_of(&["some output", "", idle])),
        PaneState::Unknown
    );
    // Not for agy, whose footer is not read this way.
    assert_eq!(
        pane_state(Agent::Agy, &screen_of(&["some output", "", running])),
        PaneState::Unknown
    );
    // Uncut, too, only as the mode line: output that mentions the keys is not the footer.
    assert_eq!(
        pane_state(
            Agent::Claude,
            &screen_of(&["some output", "", "  ⏵⏵ auto mode on · esc to interrupt"])
        ),
        PaneState::Working
    );
    assert_eq!(
        pane_state(
            Agent::Claude,
            &screen_of(&["some output", "", "Press esc to interrupt the process"])
        ),
        PaneState::Unknown
    );
}

#[test]
fn a_transcript_line_that_reads_like_a_cut_footer_is_not_a_turn() {
    let quoted = "  ⏵⏵ don't ask on (shift+tab to cycle) · esc to i…";
    // Above a box whose own footer is idle.
    let text =
        fixture("claude-narrow-idle").replacen("✻ Cogitated for 48s · done 13:44", quoted, 1);
    assert!(text.contains(quoted));
    assert_eq!(
        pane_state(Agent::Claude, &parse_pane_screen(&text)),
        PaneState::Idle
    );
    // On a screen with no box, only the bottom line is the footer.
    let idle = "  ⏵⏵ don't ask on (shift+tab to cycle) · ← for ag…";
    assert_eq!(
        pane_state(
            Agent::Claude,
            &screen_of(&[quoted, "some output", "", idle])
        ),
        PaneState::Unknown
    );
    assert_eq!(
        pane_state(Agent::Claude, &screen_of(&[quoted, "some output", ""])),
        PaneState::Unknown
    );
}

#[test]
fn the_mode_footer_is_not_the_last_line_when_there_is_no_box() {
    let screen = screen_of(&[
        "the answer",
        "",
        "  ⏵⏵ don't ask on (shift+tab to cycle) · esc to i…",
    ]);
    assert_eq!(
        last_output_line(Agent::Claude, &screen).as_deref(),
        Some("the answer")
    );
}

#[test]
fn a_screen_without_an_input_box_gives_its_last_line() {
    // A question replaces the box, so there is nothing to look above; its key hints are not
    // the question.
    let question = parse_pane_screen(fixture("claude-question"));
    assert_eq!(
        last_output_line(Agent::Claude, &question).as_deref(),
        Some("4. Chat about this")
    );
    // An agent whose screen is not known has no box to find, whatever it draws.
    let generic = parse_pane_screen("$ make\ncc -o a a.c\n\n  built a\n\n");
    assert_eq!(
        last_output_line(Agent::Generic, &generic).as_deref(),
        Some("built a")
    );
}

#[test]
fn a_line_that_only_mentions_a_key_is_not_a_hint() {
    let screen = parse_pane_screen("building\nPress Esc to cancel the build\n");
    assert_eq!(
        last_output_line(Agent::Generic, &screen).as_deref(),
        Some("Press Esc to cancel the build")
    );
}

#[test]
fn the_last_line_has_no_escapes_and_is_cut_short() {
    let coloured = parse_pane_screen("\x1b[31m\x1b[1merror\x1b[0m: no such file\n");
    assert_eq!(
        last_output_line(Agent::Generic, &coloured).as_deref(),
        Some("error: no such file")
    );
    let long = parse_pane_screen(&format!("{}\n", "あ".repeat(250)));
    let line = last_output_line(Agent::Generic, &long).unwrap();
    assert_eq!(line.chars().count(), LAST_LINE_CHARS + 1);
    assert!(line.ends_with('…'), "{line}");
    // A line of exactly the limit is whole.
    let exact = parse_pane_screen(&format!("{}\n", "a".repeat(LAST_LINE_CHARS)));
    assert_eq!(
        last_output_line(Agent::Generic, &exact).map(|l| l.len()),
        Some(LAST_LINE_CHARS)
    );
}

#[test]
fn a_blank_screen_has_no_last_line() {
    for agent in [Agent::Claude, Agent::Agy, Agent::Generic] {
        let blank = parse_pane_screen("\n  \n\n");
        assert_eq!(last_output_line(agent, &blank), None);
    }
    // Only a box and its footer: nothing was written above it.
    let empty_box = parse_pane_screen(&format!(
        "\n\n{rule}\n❯\n{rule}\n  ? for shortcuts\n",
        rule = "─".repeat(40)
    ));
    assert_eq!(last_output_line(Agent::Claude, &empty_box), None);
}

#[test]
fn a_turn_past_a_minute_is_still_a_turn_in_progress() {
    // The timer runs `3s`, then `1m 5s`, then `1h 2m`.
    let working = fixture("claude-working");
    assert!(working.contains("(3s ·"), "{working}");
    for timer in ["(59s ·", "(1m 5s ·", "(12m ·", "(1h 2m ·"] {
        let mut screen = parse_pane_screen(working);
        screen.text = screen.text.replace("(3s ·", timer);
        assert_eq!(
            pane_state(Agent::Claude, &screen),
            PaneState::Working,
            "{timer}"
        );
    }
    // The line a finished turn leaves has no brackets to read.
    let mut done = parse_pane_screen(working);
    done.text = done
        .text
        .replace("Pondering… (3s · thinking)", "Baked for 1m 5s · done");
    assert_eq!(pane_state(Agent::Claude, &done), PaneState::Idle);
}

#[test]
fn a_spinner_line_before_its_first_tick_is_a_turn_too() {
    let working = fixture("claude-working");
    let mut screen = parse_pane_screen(working);
    screen.text = screen
        .text
        .replace("Pondering… (3s · thinking)", "Pondering…");
    assert_eq!(pane_state(Agent::Claude, &screen), PaneState::Working);
    // The dot also leads ordinary lines; one ending in an ellipsis is not a spinner.
    let mut listed = parse_pane_screen(working);
    listed.text = listed
        .text
        .replace("✻ Pondering… (3s · thinking)", "· and so on…");
    assert_eq!(pane_state(Agent::Claude, &listed), PaneState::Idle);
}

#[test]
fn the_ascii_spinner_of_other_platforms_is_a_turn_and_a_bullet_is_not() {
    let working = fixture("claude-working");
    let mut star = parse_pane_screen(working);
    star.text = star.text.replace('✻', "*");
    assert_eq!(pane_state(Agent::Claude, &star), PaneState::Working);
    let mut bullet = parse_pane_screen(working);
    bullet.text = bullet
        .text
        .replace("✻ Pondering… (3s · thinking)", "* item in a list");
    assert_eq!(pane_state(Agent::Claude, &bullet), PaneState::Idle);
}

#[test]
fn an_echo_of_an_old_numbered_message_in_the_transcript_is_not_a_question() {
    for (agent, name, echo) in [
        (Agent::Claude, "claude-idle-after-turn", "❯ 1. do this"),
        (Agent::Agy, "agy-idle-after-turn", "> 1. do this"),
    ] {
        let mut screen = parse_pane_screen(fixture(name));
        screen.text = format!("{echo}\n{}", screen.text);
        assert_eq!(pane_state(agent, &screen), PaneState::Idle, "{name}");
    }
    // Typed in the box, it is still somebody typing.
    let mut typing = parse_pane_screen(fixture("claude-typing"));
    typing.text = typing.text.replace("hello typed", "1. foo");
    assert_eq!(pane_state(Agent::Claude, &typing), PaneState::Typing);
    let mut typing = parse_pane_screen(fixture("agy-typing"));
    typing.text = typing.text.replace("hello typed", "1. foo");
    assert_eq!(pane_state(Agent::Agy, &typing), PaneState::Typing);
}

#[test]
fn a_pane_in_copy_mode_is_not_typed_into() {
    for (agent, name, _) in FIXTURES {
        let mut screen = parse_pane_screen(fixture(name));
        screen.in_mode = true;
        assert_eq!(pane_state(*agent, &screen), PaneState::CopyMode, "{name}");
    }
}

#[test]
fn an_agent_of_unknown_kind_is_never_looked_at() {
    for (_, name, _) in FIXTURES {
        let screen = parse_pane_screen(fixture(name));
        assert_eq!(
            pane_state(Agent::Generic, &screen),
            PaneState::Idle,
            "{name}"
        );
    }
}

#[test]
fn a_screen_that_is_not_the_agents_is_unknown() {
    for text in [
        "",
        "$ ",
        "user@host project % ls\nCargo.toml  src\nuser@host project %",
        "❯ not in a box\n",
    ] {
        let screen = parse_pane_screen(&format!("{text}\n{PANE_META_SEPARATOR}\n0\t0\t0\n"));
        for agent in [Agent::Claude, Agent::Agy] {
            assert_eq!(pane_state(agent, &screen), PaneState::Unknown, "{text:?}");
        }
    }
}

#[test]
fn a_prompt_with_a_lot_under_it_is_not_taken_for_the_input_box() {
    let rule = "─".repeat(40);
    let mut text = format!("{rule}\n❯\n{rule}\n");
    for n in 0..=MAX_LINES_BELOW_INPUT {
        text.push_str(&format!("something drawn over it {n}\n"));
    }
    let screen = parse_pane_screen(&format!("{text}{PANE_META_SEPARATOR}\n0\t0\t0\n"));
    assert_eq!(pane_state(Agent::Claude, &screen), PaneState::Unknown);
}

/// The agent-list rows under the box of `claude-325-agents3-working`, as drawn.
const AGENT_ROW_3: &str = "  ◯ general-purpose  Sleep task 3";

#[test]
fn the_list_of_background_agents_is_not_counted_against_the_box() {
    let screen = parse_pane_screen(fixture("claude-325-agents3-working"));
    // Three agents are six non-blank rows under the box: the status line, the mode line,
    // `⏺ main` and one row each.
    let plain: Vec<_> = screen.text.lines().collect();
    let bottom = plain
        .iter()
        .rposition(|l| l.starts_with("────"))
        .expect("the box's bottom rule");
    let under = plain[bottom + 1..]
        .iter()
        .filter(|l| !l.trim().is_empty())
        .count();
    assert!(under > MAX_LINES_BELOW_INPUT, "{under}");
    // And still the box, so what is above it is what the agent last wrote, and nothing is
    // asked.
    assert_eq!(
        last_output_line(Agent::Claude, &screen).as_deref(),
        Some("✻ Working… (6s · ↓ 688 tokens)")
    );
    for (name, last) in [
        (
            "claude-325-agents2-idle",
            "✻ Waiting for 2 background agents to finish",
        ),
        (
            "claude-325-agents3-idle",
            "✻ Waiting for 3 background agents to finish",
        ),
        (
            "claude-325-narrow-agents3-idle",
            "✻ Waiting for 3 background agents to finish",
        ),
    ] {
        let screen = parse_pane_screen(fixture(name));
        assert_eq!(
            last_output_line(Agent::Claude, &screen).as_deref(),
            Some(last),
            "{name}"
        );
    }
    for (_, name, _) in FIXTURES.iter().filter(|(_, n, _)| n.contains("agents")) {
        assert!(
            pane_prompt(Agent::Claude, &parse_pane_screen(fixture(name))).is_none(),
            "{name}"
        );
    }
}

#[test]
fn a_foreign_row_in_the_agent_list_leaves_the_box_discarded() {
    // The list is exempt only when every row of it is one: with something else among them
    // nothing is, and six rows under a box is something drawn over it.
    let text = fixture("claude-325-agents3-working");
    let foreign = text
        .lines()
        .map(|l| {
            if l.starts_with(AGENT_ROW_3) {
                "  something else drawn here"
            } else {
                l
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert_ne!(foreign, text);
    assert_eq!(
        pane_state(Agent::Claude, &parse_pane_screen(&foreign)),
        PaneState::Unknown
    );
    // A `⏺ main` that is not the list's own row is no start of one either.
    let quoted = text.replace("  ⏺ main", "  ⏺ maintenance notes");
    assert_eq!(
        pane_state(Agent::Claude, &parse_pane_screen(&quoted)),
        PaneState::Unknown
    );
    // Nor is a list with the rows above it: only what runs to the bottom of the screen.
    let above = text.replace("  ⏺ main", "  ◯ main");
    assert_eq!(
        pane_state(Agent::Claude, &parse_pane_screen(&above)),
        PaneState::Unknown
    );
}

#[test]
fn the_ctrl_o_transcript_is_the_bottom_line_alone() {
    let footer = "  Showing detailed transcript · ctrl+o to toggle · ? for shortcuts       verbose";
    let state = |lines: &[&str]| pane_state(Agent::Claude, &screen_of(lines));
    assert_eq!(state(&["some output", "", footer]), PaneState::Transcript);
    assert_eq!(state(&["some output", footer, ""]), PaneState::Transcript);
    // A line that quotes the words, with anything under it, is output.
    assert_eq!(
        state(&[footer, "some output", "", "  more output"]),
        PaneState::Unknown
    );
    // Above a live box it is a line of the transcript.
    let mut screen = parse_pane_screen(fixture("claude-325-idle"));
    screen.text = format!("{footer}\n{}", screen.text);
    assert_eq!(pane_state(Agent::Claude, &screen), PaneState::Idle);
    // Only Claude Code has the view.
    assert_eq!(
        pane_state(Agent::Agy, &screen_of(&["some output", "", footer])),
        PaneState::Unknown
    );
    assert!(
        PaneState::Transcript
            .why_not_typed()
            .contains("ctrl+o transcript view is open")
    );
}

#[test]
fn the_transcript_is_known_before_an_echoed_menu_is_looked_for() {
    // An echo of what the person once typed, in a screen with no box to put it above.
    let text = fixture("claude-325-transcript").replacen(
        "❯ Write a 120 line poem about oceans, one short line per paragraph, no tools",
        "❯ 1. do this",
        1,
    );
    assert!(text.contains("❯ 1. do this"));
    assert_eq!(
        pane_state(Agent::Claude, &parse_pane_screen(&text)),
        PaneState::Transcript
    );
}

#[test]
fn a_spinner_over_only_chrome_is_a_turn_even_without_a_box() {
    let rule = "─".repeat(40);
    let spinner = "✻ Working… (6s · ↓ 688 tokens)";
    let tip = "  ⎿ \u{a0}Tip: Use /config to change your default permission mode";
    let mode = "  ⏵⏵ auto mode on (shift+tab to cycle)";
    let hint = format!("{}◐ medium · /effort", " ".repeat(30));
    let state = |lines: &[&str]| pane_state(Agent::Claude, &screen_of(lines));
    assert_eq!(
        state(&[
            "output",
            "",
            spinner,
            tip,
            &hint,
            &rule,
            mode,
            "",
            "  ⏺ main",
            "  ◯ general-purpose  one     1s · ↓ 1.2k tokens",
            "  ◯ general-purpose  two     1s · ↓ 1.2k tokens",
            "  ◯ general-purpose  three   1s · ↓ 1.2k tokens",
            "  ◯ general-purpose  four    1s · ↓ 1.2k tokens"
        ]),
        PaneState::Working
    );
    // Without the list, too, and with the spinner on the last line.
    assert_eq!(
        state(&["output", "", spinner, &rule, mode]),
        PaneState::Working
    );
    assert_eq!(state(&["output", "", spinner]), PaneState::Working);
    // Anything else under it is not known.
    assert_eq!(
        state(&["output", spinner, "  something else", &rule, mode]),
        PaneState::Unknown
    );
    assert_eq!(
        state(&[
            "output",
            spinner,
            &rule,
            mode,
            "",
            "  ⏺ main",
            "  some output"
        ]),
        PaneState::Unknown
    );
    assert_eq!(
        state(&[
            "output",
            spinner,
            &rule,
            mode,
            "  ⏺ main",
            "  ◯ agent  1s",
            "  text"
        ]),
        PaneState::Unknown
    );
    // No spinner line, or a finished turn's line, is not a turn.
    assert_eq!(state(&["output", "", &rule, mode]), PaneState::Unknown);
    assert_eq!(
        state(&["✻ Worked for 4s · done 2:20", &rule, mode]),
        PaneState::Unknown
    );
    // Only for Claude.
    assert_eq!(
        pane_state(
            Agent::Agy,
            &screen_of(&["output", "", spinner, &rule, mode])
        ),
        PaneState::Unknown
    );
}

#[test]
fn escapes_other_than_colours_leave_only_the_text() {
    // An OSC 8 hyperlink ends with `ESC \\` or BEL; the text between stays.
    let link = "see \x1b]8;id=1;https://example.com/a\x1b\\the docs\x1b]8;;\x1b\\ now";
    assert_eq!(strip_escapes(link), "see the docs now");
    let bel = "\x1b]8;;https://example.com\x07text\x1b]8;;\x07!";
    assert_eq!(strip_escapes(bel), "text!");
    assert_eq!(strip_escapes("\x1b[1mbold\x1b[0m"), "bold");
    assert_eq!(strip_escapes("\x1b(Bx\x1b7y\x1b8z"), "xyz");
    // Cut off in the middle of one, nothing is left over.
    assert_eq!(strip_escapes("a\x1b]8;;http"), "a");
    assert_eq!(strip_escapes("a\x1b"), "a");
    // A command cut off by the next sequence leaves that one to be read, not its debris.
    assert_eq!(strip_escapes("a\x1b]8;;url\x1b[31mtext\x1b[0m"), "atext");
    // What follows a stray ESC and could not end an escape is text.
    assert_eq!(strip_escapes("❯ \x1bあ"), "❯ あ");
}

#[test]
fn a_confirmation_is_a_question_whatever_the_box_says() {
    let rule = "─".repeat(40);
    let text = format!("Overwrite the file? (y/n)\n{rule}\n❯\n{rule}\n");
    let screen = parse_pane_screen(&format!("{text}{PANE_META_SEPARATOR}\n0\t0\t0\n"));
    assert_eq!(pane_state(Agent::Claude, &screen), PaneState::Asking);
}

/// A pane the wake looks at, played back: each capture returns the next screen (the last
/// one for as long as it is asked), and everything run is written down.
struct FakePane {
    screens: std::cell::RefCell<std::collections::VecDeque<String>>,
    log: std::cell::RefCell<Vec<String>>,
    waits: std::cell::RefCell<Vec<Duration>>,
}

impl FakePane {
    fn new(screens: &[String]) -> Self {
        FakePane {
            screens: std::cell::RefCell::new(screens.iter().cloned().collect()),
            log: Default::default(),
            waits: Default::default(),
        }
    }

    fn run(&self, cmd: &str) -> Result<String, String> {
        self.log.borrow_mut().push(cmd.to_string());
        if cmd.contains("list-panes") {
            Ok("%1\t12345\t/dev/ttys005\t@1\tadjutant\t1\tworker\n".to_string())
        } else if cmd.contains("capture-pane") {
            let mut screens = self.screens.borrow_mut();
            let next = if screens.len() > 1 {
                screens.pop_front()
            } else {
                screens.front().cloned()
            };
            next.ok_or_else(|| "no screen".to_string())
        } else if cmd.contains("send-keys") {
            Ok(format!("{WOKE_MARKER}\n"))
        } else {
            Err(format!("unexpected command: {cmd}"))
        }
    }

    fn count(&self, needle: &str) -> usize {
        self.log
            .borrow()
            .iter()
            .filter(|c| c.contains(needle))
            .count()
    }

    fn wake(&self, agent: Agent, line: &str) -> Performed {
        let term = TerminalSettings {
            preset: Some("tmux".to_string()),
            ..Default::default()
        };
        let locks = tempfile::tempdir().unwrap();
        wake_with_clock(
            |cmd| self.run(cmd),
            |d| self.waits.borrow_mut().push(d),
            locks.path(),
            Some("ttys005".to_string()),
            &term,
            None,
            &Wake::default(),
            &WakeRequest {
                pid: 12345,
                subject: "s",
                line,
                look: look_before_typing(agent),
                dry_run: false,
            },
        )
        .unwrap()
    }
}

/// `screen` with `line` typed at its prompt, as the agent would show it after the keys.
fn with_typed(screen: &str, empty: &str, line: &str) -> String {
    screen.replacen(empty, line, 1)
}

const WAKE: &str =
    "Something arrived in the inbox. Check it with adjutant_pending and deal with it.";

fn claude_idle_with_line_typed() -> String {
    with_typed(fixture("claude-typing"), "hello typed", WAKE)
}

#[test]
fn a_question_on_screen_is_not_answered_by_the_wake() {
    let pane = FakePane::new(&[fixture("claude-question").to_string()]);
    let done = pane.wake(Agent::Claude, WAKE);
    assert!(!done.ran, "{done:?}");
    assert!(
        done.description.contains("question or a menu"),
        "{}",
        done.description
    );
    assert!(
        done.description.contains("not typed"),
        "{}",
        done.description
    );
    assert_eq!(pane.count("send-keys"), 0, "{:?}", pane.log.borrow());
    // It is waited for, in case the person answers, and then given up on.
    let looks = 1 + (WAKE_READY_BUDGET.as_millis() / WAKE_READY_POLL.as_millis()) as usize;
    assert_eq!(pane.count("capture-pane"), looks);
    assert_eq!(pane.waits.borrow().len(), looks - 1);
}

#[test]
fn a_busy_agent_is_typed_into_once_it_is_back_at_its_prompt() {
    let pane = FakePane::new(&[
        fixture("claude-working").to_string(),
        fixture("claude-idle").to_string(),
        claude_idle_with_line_typed(),
    ]);
    let done = pane.wake(Agent::Claude, WAKE);
    assert!(done.ran, "{done:?}");
    assert!(
        done.description.contains("woke the session"),
        "{}",
        done.description
    );
    assert_eq!(*pane.waits.borrow(), vec![WAKE_READY_POLL]);
    let log = pane.log.borrow();
    let typed = log.iter().position(|c| c.contains("send-keys -l")).unwrap();
    let enter = log
        .iter()
        .position(|c| c.contains("send-keys -t %1 Enter"))
        .unwrap();
    assert!(typed < enter, "{log:?}");
    assert!(log[typed].contains(WAKE), "{log:?}");
}

#[test]
fn an_agent_busy_for_good_is_looked_at_for_the_whole_budget_and_then_left() {
    let pane = FakePane::new(&[fixture("agy-working").to_string()]);
    let done = pane.wake(Agent::Agy, WAKE);
    assert!(!done.ran, "{done:?}");
    assert!(
        done.description.contains("middle of a turn"),
        "{}",
        done.description
    );
    let looks = 1 + (WAKE_READY_BUDGET.as_millis() / WAKE_READY_POLL.as_millis()) as usize;
    assert_eq!(pane.count("capture-pane"), looks);
    assert_eq!(pane.count("send-keys"), 0);
}

#[test]
fn a_person_partway_through_a_message_is_left_alone() {
    let pane = FakePane::new(&[fixture("agy-typing").to_string()]);
    let done = pane.wake(Agent::Agy, WAKE);
    assert!(!done.ran, "{done:?}");
    assert!(
        done.description.contains("text typed"),
        "{}",
        done.description
    );
    assert_eq!(pane.count("send-keys"), 0);
}

#[test]
fn a_screen_that_is_not_recognised_is_not_typed_into() {
    let pane = FakePane::new(&["$ \n@@adjutant:pane@@\n0\t2\t0\n".to_string()]);
    let done = pane.wake(Agent::Claude, WAKE);
    assert!(!done.ran, "{done:?}");
    assert!(
        done.description.contains("not recognised"),
        "{}",
        done.description
    );
    assert_eq!(pane.count("send-keys"), 0);
}

#[test]
fn the_screen_a_wake_gave_up_on_is_kept_only_when_it_was_not_recognised() {
    // Forty rows, so the tail is a part of them.
    let rows: Vec<String> = (0..40).map(|n| format!("row {n}")).collect();
    let unknown = format!("{}\n@@adjutant:pane@@\n0\t2\t0\n", rows.join("\n"));
    let done = FakePane::new(&[unknown]).wake(Agent::Claude, WAKE);
    assert!(!done.ran, "{done:?}");
    let seen = done.seen.expect("the screen it gave up on");
    assert_eq!(seen.lines().count(), 20);
    assert_eq!(seen.lines().next(), Some("row 20"));
    assert_eq!(seen.lines().last(), Some("row 39"));
    // Not what was read: a question, a turn, somebody typing, the transcript view.
    for name in [
        "claude-question",
        "claude-working",
        "claude-typing",
        "claude-325-transcript",
    ] {
        let done = FakePane::new(&[fixture(name).to_string()]).wake(Agent::Claude, WAKE);
        assert!(!done.ran, "{name}: {done:?}");
        assert_eq!(done.seen, None, "{name}");
    }
    // And never in what the person is told.
    assert!(!done.description.contains("row 39"), "{}", done.description);
}

#[test]
fn a_pane_that_cannot_be_read_is_not_typed_into() {
    let pane = FakePane::new(&[]);
    let done = pane.wake(Agent::Claude, WAKE);
    assert!(!done.ran, "{done:?}");
    assert!(
        done.description.contains("could not be read"),
        "{}",
        done.description
    );
    assert_eq!(pane.count("send-keys"), 0);
}

#[test]
fn enter_is_not_pressed_when_the_line_did_not_reach_the_prompt() {
    // The screen changed between looking and typing, or the keys went somewhere else:
    // Enter would answer whatever is there.
    let pane = FakePane::new(&[fixture("claude-idle").to_string()]);
    let done = pane.wake(Agent::Claude, WAKE);
    assert!(!done.ran, "{done:?}");
    assert!(
        done.description.contains("Enter was not pressed"),
        "{}",
        done.description
    );
    assert_eq!(pane.count("send-keys -l"), 1);
    assert_eq!(pane.count("Enter"), 0);
    assert_eq!(pane.count("capture-pane"), 1 + WAKE_ECHO_LOOKS as usize);
}

#[test]
fn enter_is_not_pressed_when_the_person_started_typing_before_the_line_went_in() {
    // Their text and the line are in the box together; Enter would send both.
    let both = with_typed(
        fixture("claude-typing"),
        "hello typed",
        &format!("hello typed {WAKE}"),
    );
    let pane = FakePane::new(&[fixture("claude-idle").to_string(), both]);
    let done = pane.wake(Agent::Claude, WAKE);
    assert!(!done.ran, "{done:?}");
    assert!(done.screen, "{done:?}");
    assert!(
        done.description.contains("left at the prompt"),
        "{}",
        done.description
    );
    assert_eq!(pane.count("Enter"), 0);
}

/// One pane shared by wakes running at the same moment: what is typed in its box, and
/// what has been sent from it.
struct SharedPane {
    state: std::sync::Mutex<(String, Vec<String>)>,
}

impl SharedPane {
    fn run(&self, cmd: &str) -> Result<String, String> {
        if cmd.contains("list-panes") {
            return Ok("%1\t12345\t/dev/ttys005\t@1\tadjutant\t1\tworker\n".to_string());
        }
        if cmd.contains("capture-pane") {
            let typed = self.state.lock().unwrap().0.clone();
            // Slow enough for another wake to look in between.
            std::thread::sleep(Duration::from_millis(30));
            return Ok(if typed.is_empty() {
                fixture("claude-idle").to_string()
            } else {
                with_typed(fixture("claude-typing"), "hello typed", &typed)
            });
        }
        let mut state = self.state.lock().unwrap();
        if cmd.contains("send-keys -l") {
            let line = cmd.split('\'').nth(1).unwrap().to_string();
            if !state.0.is_empty() {
                state.0.push(' ');
            }
            state.0.push_str(&line);
        } else if cmd.contains("Enter") {
            let sent = std::mem::take(&mut state.0);
            state.1.push(sent);
            return Ok(format!("{WOKE_MARKER}\n"));
        }
        Ok(String::new())
    }
}

#[test]
fn wakes_at_the_same_moment_take_turns_at_the_pane() {
    let pane = std::sync::Arc::new(SharedPane {
        state: Default::default(),
    });
    let locks = tempfile::tempdir().unwrap();
    let term = TerminalSettings {
        preset: Some("tmux".to_string()),
        ..Default::default()
    };
    let lines = ["first line from one worker", "second line from another"];
    let results: Vec<Performed> = std::thread::scope(|scope| {
        let handles: Vec<_> = lines
            .iter()
            .map(|line| {
                let (pane, term, locks) = (&pane, &term, locks.path());
                scope.spawn(move || {
                    wake_with_clock(
                        |cmd| pane.run(cmd),
                        std::thread::sleep,
                        locks,
                        Some("ttys005".to_string()),
                        term,
                        None,
                        &Wake::default(),
                        &WakeRequest {
                            pid: 12345,
                            subject: "s",
                            line,
                            look: look_before_typing(Agent::Claude),
                            dry_run: false,
                        },
                    )
                    .unwrap()
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert!(results.iter().all(|r| r.ran), "{results:?}");
    let mut sent = pane.state.lock().unwrap().1.clone();
    sent.sort();
    assert_eq!(sent, vec![lines[0].to_string(), lines[1].to_string()]);
}

#[test]
fn a_wake_that_cannot_get_the_pane_within_the_budget_gives_up() {
    let pane = FakePane::new(&[fixture("claude-idle").to_string()]);
    let locks = tempfile::tempdir().unwrap();
    let term = TerminalSettings {
        preset: Some("tmux".to_string()),
        ..Default::default()
    };
    // Someone else holds the pane, as `lock_pane` takes it.
    let mut waited = Duration::ZERO;
    let held = lock_pane(locks.path(), term.tmux_socket(), "%1", &|_| {}, &mut waited)
        .unwrap()
        .unwrap();
    let done = wake_with_clock(
        |cmd| pane.run(cmd),
        |d| pane.waits.borrow_mut().push(d),
        locks.path(),
        Some("ttys005".to_string()),
        &term,
        None,
        &Wake::default(),
        &WakeRequest {
            pid: 12345,
            subject: "s",
            line: WAKE,
            look: look_before_typing(Agent::Claude),
            dry_run: false,
        },
    )
    .unwrap();
    assert!(!done.ran && done.screen, "{done:?}");
    assert!(
        done.description.contains("another wake"),
        "{}",
        done.description
    );
    assert_eq!(pane.count("send-keys"), 0);
    assert_eq!(pane.count("capture-pane"), 0);
    let waits = (WAKE_READY_BUDGET.as_millis() / WAKE_READY_POLL.as_millis()) as usize;
    assert_eq!(pane.waits.borrow().len(), waits);
    drop(held);
}

#[test]
fn a_line_wrapped_in_the_box_still_counts_as_shown() {
    let (first, second) = WAKE.split_at(60);
    let rule = "─".repeat(40);
    let wrapped = format!(
        "{rule}\n❯ {first}\n  {second}\n{rule}\n  footer\n{PANE_META_SEPARATOR}\n0\t2\t0\n"
    );
    let pane = FakePane::new(&[fixture("claude-idle").to_string(), wrapped]);
    let done = pane.wake(Agent::Claude, WAKE);
    assert!(done.ran, "{done:?}");
}

#[test]
fn agy_is_typed_into_at_its_prompt_too() {
    let pane = FakePane::new(&[
        fixture("agy-idle").to_string(),
        with_typed(fixture("agy-typing"), "hello typed", WAKE),
    ]);
    let done = pane.wake(Agent::Agy, WAKE);
    assert!(done.ran, "{done:?}");
    assert!(pane.waits.borrow().is_empty());
}

#[test]
fn agy_auto_mode_hint_is_idle_but_modified_or_partial_hints_are_typing() {
    const HINT: &str = "Auto mode: edits & safe commands auto-approved (shift+tab to cycle)";
    let hint_end = 2 + HINT.len() as u32;
    let screen_at = |lines: &[&str], cursor_x: u32, cursor_y: u32| {
        parse_pane_screen(&format!(
            "{}\n{PANE_META_SEPARATOR}\n0\t{cursor_x}\t{cursor_y}\n",
            lines.join("\n")
        ))
    };

    // Constructed idle fixtures read as Idle and allow waking.
    let hint_screen = parse_pane_screen(fixture("agy-idle-auto-hint"));
    assert_eq!(pane_state(Agent::Agy, &hint_screen), PaneState::Idle);
    assert!(!shows_typed_line(Agent::Agy, &hint_screen, HINT));
    let pane = FakePane::new(&[
        fixture("agy-idle-auto-hint").to_string(),
        with_typed(fixture("agy-typing"), "hello typed", WAKE),
    ]);
    let done = pane.wake(Agent::Agy, WAKE);
    assert!(done.ran, "{done:?}");

    // The exact same hint text with the cursor at the end (a typed draft) stays Typing and
    // refuses to wake without typing into the pane.
    let typed_hint_raw =
        fixture("agy-idle-auto-hint").replace("\n0\t2\t8", &format!("\n0\t{hint_end}\t8"));
    let typed_hint = parse_pane_screen(&typed_hint_raw);
    assert_eq!(typed_hint.cursor_x, hint_end);
    assert_eq!(pane_state(Agent::Agy, &typed_hint), PaneState::Typing);
    assert!(shows_typed_line(Agent::Agy, &typed_hint, HINT));
    let typed_pane = FakePane::new(&[typed_hint_raw]);
    let declined = typed_pane.wake(Agent::Agy, WAKE);
    assert!(!declined.ran && declined.screen, "{declined:?}");
    assert_eq!(typed_pane.count("send-keys"), 0);

    // Cursor in the middle of the hint or on another row also stays Typing.
    for (cx, cy) in [(10, 8), (2, 9), (0, 0)] {
        let shifted = PaneScreen {
            cursor_x: cx,
            cursor_y: cy,
            ..hint_screen.clone()
        };
        assert_eq!(
            pane_state(Agent::Agy, &shifted),
            PaneState::Typing,
            "cursor=({cx}, {cy})"
        );
    }

    // The after-turn fixture behaves the same for cursor at start vs end.
    let after_turn = parse_pane_screen(fixture("agy-idle-after-turn-auto-hint"));
    assert_eq!(pane_state(Agent::Agy, &after_turn), PaneState::Idle);
    let after_turn_typed = PaneScreen {
        cursor_x: hint_end,
        ..after_turn
    };
    assert_eq!(pane_state(Agent::Agy, &after_turn_typed), PaneState::Typing);

    // The measured ANSI-escaped hint reads as Idle with cursor at start, Typing at end.
    let escaped_lines = [
        BORDER,
        &format!("\x1b[38;5;111m>\x1b[39m \x1b[38;5;109m{HINT}"),
        BORDER,
        "? for shortcuts",
    ];
    assert_eq!(
        pane_state(Agent::Agy, &screen_at(&escaped_lines, 2, 1)),
        PaneState::Idle
    );
    assert_eq!(
        pane_state(Agent::Agy, &screen_at(&escaped_lines, hint_end, 1)),
        PaneState::Typing
    );

    // The hint wrapped across two lines inside the box reads as Idle only when the cursor
    // sits at the start of the first prompt line.
    let wrapped_lines = [
        BORDER,
        "> Auto mode: edits & safe commands",
        "  auto-approved (shift+tab to cycle)",
        BORDER,
        "? for shortcuts",
    ];
    assert_eq!(
        pane_state(Agent::Agy, &screen_at(&wrapped_lines, 2, 1)),
        PaneState::Idle
    );
    assert_eq!(
        pane_state(Agent::Agy, &screen_at(&wrapped_lines, 2, 2)),
        PaneState::Typing
    );

    // An indented prompt box expects the cursor right after its `> `.
    let indented_lines = [BORDER, &format!("  > {HINT}"), BORDER, "? for shortcuts"];
    assert_eq!(
        pane_state(Agent::Agy, &screen_at(&indented_lines, 4, 1)),
        PaneState::Idle
    );
    assert_eq!(
        pane_state(Agent::Agy, &screen_at(&indented_lines, 2, 1)),
        PaneState::Typing
    );

    // The hint on a working screen reads as Working, not Typing.
    let working_text = fixture("agy-working");
    assert!(working_text.contains("\n>\n"));
    let working = parse_pane_screen(&working_text.replace("\n>\n", &format!("\n> {HINT}\n")));
    assert_eq!(pane_state(Agent::Agy, &working), PaneState::Working);

    // Extra text after the hint, before it, on a second line, extra space after `>`,
    // or a partial hint stays Typing even when the cursor sits right after `> `.
    for prompt_lines in [
        vec![format!("> {HINT} extra")],
        vec![format!("> prefix {HINT}")],
        vec![format!("> {HINT}"), "  extra".to_string()],
        vec![format!(">  {HINT}")],
        vec!["> Auto mode: edits & safe commands".to_string()],
        vec!["> Auto mode: edits & safe commands auto-approved".to_string()],
        vec![format!("> {}", &HINT[..HINT.len() - 1])],
        vec!["> Auto mode:  edits & safe commands auto-approved (shift+tab to cycle)".to_string()],
    ] {
        let mut lines = vec![BORDER.to_string()];
        lines.extend(prompt_lines);
        lines.push(BORDER.to_string());
        lines.push("? for shortcuts".to_string());
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        assert_eq!(
            pane_state(Agent::Agy, &screen_at(&refs, 2, 1)),
            PaneState::Typing,
            "{refs:?}"
        );
    }

    // The hint string in Claude's prompt box (without faint escape) is still Typing.
    let claude = screen_at(&[BORDER, &format!("❯ {HINT}"), BORDER, MODE], 2, 1);
    assert_eq!(pane_state(Agent::Claude, &claude), PaneState::Typing);
}

#[test]
fn agy_cut_auto_mode_hint_in_narrow_pane_is_idle_but_typed_text_stays_typing() {
    const HINT: &str = "Auto mode: edits & safe commands auto-approved (shift+tab to cycle)";
    let screen_at = |lines: &[&str], cursor_x: u32, cursor_y: u32| {
        parse_pane_screen(&format!(
            "{}\n{PANE_META_SEPARATOR}\n0\t{cursor_x}\t{cursor_y}\n",
            lines.join("\n")
        ))
    };
    let narrow_hint = |width: usize, style: &str| {
        let border = "─".repeat(width);
        let available = width - 1;
        let prefix_len = available - 2 - 3; // "> " and "..."
        let prefix = &HINT[..prefix_len];
        let row = format!("\x1b[38;5;111m>\x1b[39m {style}{prefix}...");
        (border, row)
    };

    // Captured 50-column fixture reads as Idle and allows waking.
    let narrow_fixture = parse_pane_screen(fixture("agy-narrow-idle-auto-hint"));
    assert_eq!(pane_state(Agent::Agy, &narrow_fixture), PaneState::Idle);
    let pane = FakePane::new(&[
        fixture("agy-narrow-idle-auto-hint").to_string(),
        with_typed(fixture("agy-typing"), "hello typed", WAKE),
    ]);
    let done = pane.wake(Agent::Agy, WAKE);
    assert!(done.ran, "{done:?}");

    // Widths from 30 through 69 cut the hint to `border_width - 1` columns and read as Idle.
    for width in [30usize, 35, 40, 45, 50, 60, 68, 69] {
        let (border, row) = narrow_hint(width, "\x1b[38;5;109m");
        let s = screen_at(&[&border, &row, &border, "? for shortcuts"], 2, 1);
        assert_eq!(pane_state(Agent::Agy, &s), PaneState::Idle, "width={width}");
    }

    // Alternate hint styles (faint, bright ANSI foreground, truecolor) also read as Idle.
    for style in ["\x1b[2m", "\x1b[90m", "\x1b[38;2;120;130;140m"] {
        let (border, row) = narrow_hint(50, style);
        let s = screen_at(&[&border, &row, &border, "? for shortcuts"], 2, 1);
        assert_eq!(
            pane_state(Agent::Agy, &s),
            PaneState::Idle,
            "style={style:?}"
        );
    }

    // Truncated SGR colour sequences fail closed as Typing.
    for style in ["\x1b[38;5m", "\x1b[38;2;120;130m"] {
        let (border, row) = narrow_hint(50, style);
        let s = screen_at(&[&border, &row, &border, "? for shortcuts"], 2, 1);
        assert_eq!(
            pane_state(Agent::Agy, &s),
            PaneState::Typing,
            "style={style:?}"
        );
    }

    // At 70 columns the full hint fits (69 == 70 - 1) and is accepted verbatim.
    let border_70 = "─".repeat(70);
    let full_row = format!("\x1b[38;5;111m>\x1b[39m \x1b[38;5;109m{HINT}");
    let full_70 = screen_at(
        &[&border_70, &full_row, &border_70, "? for shortcuts"],
        2,
        1,
    );
    assert_eq!(pane_state(Agent::Agy, &full_70), PaneState::Idle);

    // A cut hint at 70 columns (where the full hint already fits) stays Typing.
    let cut_70 = format!("\x1b[38;5;111m>\x1b[39m \x1b[38;5;109m{}...", &HINT[..64]);
    assert_eq!(
        pane_state(
            Agent::Agy,
            &screen_at(&[&border_70, &cut_70, &border_70, "? for shortcuts"], 2, 1)
        ),
        PaneState::Typing
    );

    // Unstyled typed text matching the exact cut hint stays Typing even with cursor at `> `.
    let (border_50, unstyled_50) = narrow_hint(50, "");
    assert_eq!(
        pane_state(
            Agent::Agy,
            &screen_at(
                &[&border_50, &unstyled_50, &border_50, "? for shortcuts"],
                2,
                1
            )
        ),
        PaneState::Typing
    );

    // Cursor moved away from `> ` on a narrow hint stays Typing.
    let (border_50, styled_50) = narrow_hint(50, "\x1b[38;5;109m");
    for (cx, cy) in [(10, 1), (49, 1), (2, 2)] {
        assert_eq!(
            pane_state(
                Agent::Agy,
                &screen_at(
                    &[&border_50, &styled_50, &border_50, "? for shortcuts"],
                    cx,
                    cy
                )
            ),
            PaneState::Typing,
            "cursor=({cx}, {cy})"
        );
    }

    // A wide pane holding the same cut text (not cut because of width) stays Typing.
    let wide_border = "─".repeat(100);
    assert_eq!(
        pane_state(
            Agent::Agy,
            &screen_at(
                &[&wide_border, &styled_50, &wide_border, "? for shortcuts"],
                2,
                1
            )
        ),
        PaneState::Typing
    );

    // A pane so narrow that the prefix is below 20 characters stays Typing.
    let (border_25, styled_25) = narrow_hint(25, "\x1b[38;5;109m");
    assert_eq!(
        pane_state(
            Agent::Agy,
            &screen_at(
                &[&border_25, &styled_25, &border_25, "? for shortcuts"],
                2,
                1
            )
        ),
        PaneState::Typing
    );

    // A cut hint whose second line holds wrapped text inside the box stays Typing.
    assert_eq!(
        pane_state(
            Agent::Agy,
            &screen_at(
                &[
                    &border_50,
                    &styled_50,
                    "  ...",
                    &border_50,
                    "? for shortcuts"
                ],
                2,
                1
            )
        ),
        PaneState::Typing
    );

    // A cut hint on a working screen still reads as Working.
    let working_text = fixture("agy-working");
    assert!(working_text.contains("\n>\n"));
    let working_border = "─".repeat(50);
    let working = parse_pane_screen(
        &working_text
            .replace(&"─".repeat(100), &working_border)
            .replace("\n>\n", &format!("\n{styled_50}\n")),
    );
    assert_eq!(pane_state(Agent::Agy, &working), PaneState::Working);

    // The cut hint text in Claude's prompt box (without faint) is still Typing.
    let claude_cut = format!("❯ {}...", &HINT[..44]);
    let claude = screen_at(&[&border_50, &claude_cut, &border_50, MODE], 2, 1);
    assert_eq!(pane_state(Agent::Claude, &claude), PaneState::Typing);
}

#[test]
fn agy_auto_mode_hint_survives_leading_blank_rows_through_capture_path() {
    use std::os::unix::fs::PermissionsExt;

    let sh_quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let dir = tempfile::tempdir().unwrap();
    let screen_file = dir.path().join("screen.txt");
    let meta_file = dir.path().join("meta.txt");
    let stub = dir.path().join("tmux");
    // Stub tmux so this never touches a real tmux server.
    let stub_script = format!(
        "#!/bin/sh\nmode=\"\"\nfor arg in \"$@\"; do\n  case \"$arg\" in\n    list-panes) mode=list ;;\n    capture-pane) mode=capture ;;\n    send-keys) mode=send ;;\n  esac\ndone\ncase \"$mode\" in\n  list) printf '%%1\\t12345\\t/dev/ttys005\\t@1\\tadjutant\\t1\\tworker\\n' ;;\n  capture) exec cat {} ;;\n  send) printf '{WOKE_MARKER}\\n' ;;\n  *) exec cat {} ;;\nesac\n",
        sh_quote(&screen_file.display().to_string()),
        sh_quote(&meta_file.display().to_string()),
    );
    std::fs::write(&stub, stub_script).unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();

    let path_prefix = format!(
        "export PATH={}:/usr/bin:/bin; ",
        sh_quote(&dir.path().display().to_string())
    );
    let raw_fixture = fixture("agy-idle-auto-hint");
    let (base_text, _) = raw_fixture.split_once(PANE_META_SEPARATOR).unwrap();
    assert!(base_text.starts_with('\n'), "{base_text:?}");

    for (extra_blank_rows, cursor_y) in [(0usize, 8u32), (2usize, 10u32)] {
        let screen_text = format!("{}{base_text}", "\n".repeat(extra_blank_rows));
        std::fs::write(&screen_file, &screen_text).unwrap();
        std::fs::write(&meta_file, format!("0\t2\t{cursor_y}\n")).unwrap();

        let screen = look_at_tmux_pane_with(
            &|cmd| crate::infra::shell::run_shell_raw(&format!("{path_prefix}{cmd}")),
            None,
            "%1",
        )
        .unwrap();
        assert_eq!(
            pane_state(Agent::Agy, &screen),
            PaneState::Idle,
            "extra_blank_rows={extra_blank_rows}"
        );

        // Passing the same capture through run_shell trims leading blank rows and shifts rows up.
        let trimmed = look_at_tmux_pane_with(
            &|cmd| crate::infra::shell::run_shell(&format!("{path_prefix}{cmd}")),
            None,
            "%1",
        )
        .unwrap();
        assert_eq!(
            pane_state(Agent::Agy, &trimmed),
            PaneState::Typing,
            "extra_blank_rows={extra_blank_rows}"
        );
    }

    // Wake path end-to-end through run_shell_raw: first look sees Idle with a leading blank row,
    // second look sees the wake text typed at the prompt.
    let looks = std::cell::Cell::new(0usize);
    std::fs::write(&screen_file, base_text).unwrap();
    std::fs::write(&meta_file, "0\t2\t8\n").unwrap();
    let typed_screen = with_typed(fixture("agy-typing"), "hello typed", WAKE);
    let (typed_text, _) = typed_screen.split_once(PANE_META_SEPARATOR).unwrap();
    let term = TerminalSettings {
        preset: Some("tmux".to_string()),
        ..Default::default()
    };
    let locks = tempfile::tempdir().unwrap();
    let done = wake_with_clock(
        |cmd| {
            if cmd.contains("send-keys -l") {
                std::fs::write(&screen_file, typed_text).unwrap();
            }
            if cmd.contains("capture-pane") {
                looks.set(looks.get() + 1);
            }
            crate::infra::shell::run_shell_raw(&format!("{path_prefix}{cmd}"))
        },
        |_| {},
        locks.path(),
        Some("ttys005".to_string()),
        &term,
        None,
        &Wake::default(),
        &WakeRequest {
            pid: 12345,
            subject: "s",
            line: WAKE,
            look: look_before_typing(Agent::Agy),
            dry_run: false,
        },
    )
    .unwrap();
    assert!(done.ran, "{done:?}");
    assert!(looks.get() >= 2, "looks={}", looks.get());
}

#[test]
fn claude_screen_readings_are_unchanged_by_leading_blank_rows() {
    use std::os::unix::fs::PermissionsExt;

    let with_leading = |raw: &str, count: usize| {
        let (body, meta) = raw.split_once(PANE_META_SEPARATOR).unwrap();
        let trimmed = body.trim_start_matches('\n');
        format!("{}{trimmed}{PANE_META_SEPARATOR}{meta}", "\n".repeat(count))
    };

    for (agent, name, expected) in FIXTURES.iter().filter(|(a, _, _)| *a == Agent::Claude) {
        let raw = fixture(name);
        for count in [0, 1, 3] {
            let screen = parse_pane_screen(&with_leading(raw, count));
            assert_eq!(
                pane_state(*agent, &screen),
                *expected,
                "{name} with {count} leading blank rows"
            );
        }
    }

    for name in ["claude-menu", "claude-354-menu", "claude-354-narrow-menu"] {
        let raw = fixture(name);
        let baseline = trust_dialog(Agent::Claude, &parse_pane_screen(&with_leading(raw, 0)));
        assert!(baseline.is_some(), "{name}");
        for count in [1, 3] {
            let screen = parse_pane_screen(&with_leading(raw, count));
            assert_eq!(
                trust_dialog(Agent::Claude, &screen),
                baseline,
                "{name} with {count} leading blank rows"
            );
        }
    }

    for name in [
        "claude-idle-after-turn",
        "claude-working",
        "claude-narrow-idle",
        "claude-question",
    ] {
        let raw = fixture(name);
        let baseline = last_output_line(Agent::Claude, &parse_pane_screen(&with_leading(raw, 0)));
        assert!(baseline.is_some(), "{name}");
        for count in [1, 3] {
            let screen = parse_pane_screen(&with_leading(raw, count));
            assert_eq!(
                last_output_line(Agent::Claude, &screen),
                baseline,
                "{name} with {count} leading blank rows"
            );
        }
    }

    // Also run representative Claude fixtures through the real run_shell_raw capture path.
    let sh_quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let dir = tempfile::tempdir().unwrap();
    let screen_file = dir.path().join("screen.txt");
    let meta_file = dir.path().join("meta.txt");
    let stub = dir.path().join("tmux");
    let stub_script = format!(
        "#!/bin/sh\nfor arg in \"$@\"; do\n  if [ \"$arg\" = capture-pane ]; then\n    exec cat {}\n  fi\ndone\nexec cat {}\n",
        sh_quote(&screen_file.display().to_string()),
        sh_quote(&meta_file.display().to_string()),
    );
    std::fs::write(&stub, stub_script).unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path_prefix = format!(
        "export PATH={}:/usr/bin:/bin; ",
        sh_quote(&dir.path().display().to_string())
    );
    for (name, expected_state) in [
        ("claude-idle", PaneState::Idle),
        ("claude-idle-after-turn", PaneState::Idle),
        ("claude-menu", PaneState::Asking),
        ("claude-354-menu", PaneState::Asking),
    ] {
        let raw = fixture(name);
        let (body, meta) = raw.split_once(PANE_META_SEPARATOR).unwrap();
        std::fs::write(&screen_file, body).unwrap();
        std::fs::write(&meta_file, meta.trim_start_matches('\n')).unwrap();
        let screen = look_at_tmux_pane_with(
            &|cmd| crate::infra::shell::run_shell_raw(&format!("{path_prefix}{cmd}")),
            None,
            "%1",
        )
        .unwrap();
        assert_eq!(pane_state(Agent::Claude, &screen), expected_state, "{name}");
        let direct = parse_pane_screen(raw);
        assert_eq!(
            trust_dialog(Agent::Claude, &screen),
            trust_dialog(Agent::Claude, &direct),
            "{name} trust_dialog"
        );
        assert_eq!(
            last_output_line(Agent::Claude, &screen),
            last_output_line(Agent::Claude, &direct),
            "{name} last_output_line"
        );
    }
}

#[test]
fn where_the_screen_is_not_read_nothing_is_captured() {
    // Generic: today's single script, typed without looking.
    let pane = FakePane::new(&[]);
    let done = pane.wake(Agent::Generic, WAKE);
    assert!(done.ran, "{done:?}");
    assert_eq!(pane.count("capture-pane"), 0);
    assert!(done.script.contains("sleep"), "{}", done.script);

    // A dry run only prints.
    let pane = FakePane::new(&[]);
    let term = TerminalSettings {
        preset: Some("tmux".to_string()),
        ..Default::default()
    };
    let locks = tempfile::tempdir().unwrap();
    let done = wake_with_clock(
        |cmd| pane.run(cmd),
        |d| pane.waits.borrow_mut().push(d),
        locks.path(),
        None,
        &term,
        None,
        &Wake::default(),
        &WakeRequest {
            pid: 12345,
            subject: "s",
            line: WAKE,
            look: look_before_typing(Agent::Claude),
            dry_run: true,
        },
    );
    // No tty, so the pane is found by pid.
    let done = done.unwrap();
    assert_eq!(pane.count("capture-pane"), 0);
    assert!(done.script.contains("send-keys -l"), "{}", done.script);
    assert!(!done.ran);

    // A template is someone else's command; the built-in for another terminal is too.
    for (wake, terminal) in [
        (
            Wake {
                hook: Hook::Command("tmux send-keys -t {tty} {line} Enter".into()),
                line: None,
            },
            term.clone(),
        ),
        (Wake::default(), TerminalSettings::default()),
    ] {
        let pane = FakePane::new(&[]);
        let locks = tempfile::tempdir().unwrap();
        let done = wake_with_clock(
            |cmd| {
                pane.log.borrow_mut().push(cmd.to_string());
                Ok(WOKE_MARKER.to_string())
            },
            |d| pane.waits.borrow_mut().push(d),
            locks.path(),
            Some("ttys005".to_string()),
            &terminal,
            None,
            &wake,
            &WakeRequest {
                pid: 12345,
                subject: "s",
                line: WAKE,
                look: look_before_typing(Agent::Claude),
                dry_run: false,
            },
        )
        .unwrap();
        assert!(done.ran, "{done:?}");
        assert_eq!(pane.count("capture-pane"), 0, "{:?}", pane.log.borrow());
        assert!(pane.waits.borrow().is_empty());
    }
}

// ── what counts as a running turn above and under the box ────────

const BORDER: &str = "────────────────────────────────────────────────────────────────────────────────────────────────────";
const MODE: &str = "  ⏵⏵ auto mode on (shift+tab to cycle)";

/// A Claude screen: `above` the box, an empty box, `under` it (the mode line is added).
fn claude_box(above: &[&str], under: &[&str]) -> PaneScreen {
    let mut lines: Vec<&str> = above.to_vec();
    lines.extend([BORDER, "❯\u{a0}", BORDER]);
    lines.extend(under);
    screen_of(&lines)
}

fn claude_state(above: &[&str], under: &[&str]) -> PaneState {
    pane_state(Agent::Claude, &claude_box(above, under))
}

#[test]
fn a_reply_quoting_the_footer_words_is_idle() {
    assert_eq!(
        claude_state(
            &[
                "⏺ press esc to interrupt to stop a turn",
                "✻ Crunched for 2s · done 22:26",
                ""
            ],
            &["  Opus 5.5", MODE]
        ),
        PaneState::Idle
    );
    // Right above the box, with nothing between.
    assert_eq!(
        claude_state(&["", "⏺ hit esc to interrupt"], &[MODE]),
        PaneState::Idle
    );
}

#[test]
fn a_quoted_spinner_is_idle() {
    // Indented under `⏺`, as Claude draws the rest of a reply.
    assert_eq!(
        claude_state(
            &["⏺ Here:", "    ✻ Pondering… (6s · thinking)", ""],
            &[MODE]
        ),
        PaneState::Idle
    );
    // A spinner followed by a row at column 0 before the box is not the live one.
    assert_eq!(
        claude_state(&["✻ Pondering… (6s · thinking)", "⏺ a reply", ""], &[MODE]),
        PaneState::Idle
    );
    // At column 0 with a blank and the tip between, it is the live one.
    assert_eq!(
        claude_state(
            &["✻ Pondering… (6s · thinking)", "  ⎿  Tip: Use /config", ""],
            &[MODE]
        ),
        PaneState::Working
    );
}

#[test]
fn a_running_turn_with_only_an_indented_spinner_reads_idle() {
    // Intended: the live spinner is drawn at column 0 in every capture. An indented one is
    // a transcript line that quotes it, and typing into a running turn because of such a
    // line would be worse than leaving a (never seen) indented live spinner for the next
    // look at the pane.
    assert_eq!(
        claude_state(&["  ✻ Pondering… (6s · thinking)", ""], &[MODE]),
        PaneState::Idle
    );
}

#[test]
fn the_whole_footer_words_under_the_box_are_a_running_turn() {
    assert_eq!(
        claude_state(
            &["⏺ a reply", ""],
            &["  Opus 5.5", "  ⏵⏵ auto mode on · esc to interrupt"]
        ),
        PaneState::Working
    );
}

#[test]
fn a_background_agent_row_quoting_the_footer_words_is_not_a_running_turn() {
    assert_eq!(
        claude_state(
            &["⏺ a reply", ""],
            &[
                "  Opus 5.5",
                MODE,
                "",
                "  ⏺ main",
                "  ◯ general-purpose  press esc to interrupt to stop      37s · ↓ 1.2k tokens",
            ]
        ),
        PaneState::Idle
    );
}

#[test]
fn a_queued_message_or_task_list_around_the_spinner_is_still_working() {
    // As captured: queued messages are drawn above the spinner, the task list under it,
    // indented, so the spinner is the first row at column 0 above the box.
    assert_eq!(
        claude_state(
            &[
                "❯ queued message",
                "  ctrl+x ctrl+s to send now",
                "",
                "✳ step two… (22s · ↓ 775 tokens)",
                "  ⎿  ✔ step one",
                "     ◼ step two",
                "",
            ],
            &[MODE]
        ),
        PaneState::Working
    );
}

// ── prompt suggestions ───────────────────────────────────────────

#[test]
fn prompt_suggestion_reads_live_358_capture_and_rejects_example_and_narrow_cut() {
    let suggested = parse_pane_screen(fixture("claude-358-suggestion"));
    assert_eq!(
        prompt_suggestion(Agent::Claude, &suggested).as_deref(),
        Some("Add a test for an empty file too")
    );
    assert_eq!(prompt_suggestion(Agent::Agy, &suggested), None);
    assert_eq!(prompt_suggestion(Agent::Generic, &suggested), None);

    // Fresh-session example commands must never be returned as suggestions.
    let example_358 = parse_pane_screen(fixture("claude-358-example-cmd"));
    assert_eq!(prompt_suggestion(Agent::Claude, &example_358), None);
    let example_284 = parse_pane_screen(fixture("claude-idle"));
    assert_eq!(prompt_suggestion(Agent::Claude, &example_284), None);

    // Narrow truncated suggestions ending in `…` are rejected rather than filling a cut string.
    let narrow = parse_pane_screen(fixture("claude-358-suggestion-narrow"));
    assert_eq!(prompt_suggestion(Agent::Claude, &narrow), None);
}

#[test]
fn prompt_suggestion_accepts_all_faint_and_japanese_single_line_and_rejects_ambiguous_states() {
    let rule = "─".repeat(40);
    let make = |above: &[&str], input_rows: &[&str], under: &[&str], cursor_x: u32| {
        let mut rows: Vec<&str> = Vec::new();
        rows.extend_from_slice(above);
        rows.push(&rule);
        let cursor_y = rows.len() as u32;
        rows.extend_from_slice(input_rows);
        rows.push(&rule);
        rows.extend_from_slice(under);
        PaneScreen {
            text: rows.join("\n"),
            in_mode: false,
            cursor_x,
            cursor_y,
        }
    };
    let done_turn = &["⏺ Done.", "✻ Cooked for 3s · done 12:00", ""];

    // Earlier Claude Code style: every character faint (\x1b[2m).
    let all_faint = make(
        done_turn,
        &["\x1b[39m❯\u{a0}\x1b[2mRun the unit tests\x1b[0m"],
        &[MODE],
        2,
    );
    assert_eq!(
        prompt_suggestion(Agent::Claude, &all_faint).as_deref(),
        Some("Run the unit tests")
    );

    // Wide Japanese suggestion on a single line (2.1.358 style).
    let jp = make(
        done_turn,
        &["\x1b[39m❯\u{a0}\x1b[7mテ\x1b[0;2mストを追加する\x1b[0m"],
        &[MODE],
        2,
    );
    assert_eq!(
        prompt_suggestion(Agent::Claude, &jp).as_deref(),
        Some("テストを追加する")
    );

    // Typed text (even with a reverse cursor on the first char) is never a suggestion.
    let typed = make(
        done_turn,
        &["\x1b[39m❯\u{a0}\x1b[7mA\x1b[0mdd a test"],
        &[MODE],
        2,
    );
    assert_eq!(prompt_suggestion(Agent::Claude, &typed), None);

    // A single reverse-video char with no faint continuation is rejected.
    let one_char = make(done_turn, &["\x1b[39m❯\u{a0}\x1b[7mA\x1b[0m"], &[MODE], 2);
    assert_eq!(prompt_suggestion(Agent::Claude, &one_char), None);

    // A wake line typed into the box is not faint and never returned.
    let wake = make(
        done_turn,
        &["\x1b[39m❯\u{a0}The hub sent you something"],
        &[MODE],
        2,
    );
    assert_eq!(prompt_suggestion(Agent::Claude, &wake), None);

    // Fresh-session banner with no completed turn is rejected even if the text does not start with Try.
    let banner_only = make(
        &[" Claude Code v2.1.358", ""],
        &["\x1b[39m❯\u{a0}\x1b[7mA\x1b[0;2mdd a test\x1b[0m"],
        &[MODE],
        2,
    );
    assert_eq!(prompt_suggestion(Agent::Claude, &banner_only), None);

    // Multi-line input box is rejected so wrapped text is never joined ambiguously.
    let multi = make(
        done_turn,
        &[
            "\x1b[39m❯\u{a0}\x1b[7mA\x1b[0;2mdd a test",
            "\x1b[2mfor empty files\x1b[0m",
        ],
        &[MODE],
        2,
    );
    assert_eq!(prompt_suggestion(Agent::Claude, &multi), None);

    // Cursor not parked at prompt start is rejected.
    let wrong_cursor = make(
        done_turn,
        &["\x1b[39m❯\u{a0}\x1b[7mA\x1b[0;2mdd a test\x1b[0m"],
        &[MODE],
        5,
    );
    assert_eq!(prompt_suggestion(Agent::Claude, &wrong_cursor), None);

    // Running turn, asking prompt, copy mode, and transcript view are all rejected.
    let running = make(
        &["✻ Thinking… (3s · thinking)", ""],
        &["\x1b[39m❯\u{a0}\x1b[7mA\x1b[0;2mdd a test\x1b[0m"],
        &[MODE],
        2,
    );
    assert_eq!(prompt_suggestion(Agent::Claude, &running), None);

    let mut copy_mode = all_faint.clone();
    copy_mode.in_mode = true;
    assert_eq!(prompt_suggestion(Agent::Claude, &copy_mode), None);

    let perm = parse_pane_screen(fixture("claude-permission"));
    assert_eq!(prompt_suggestion(Agent::Claude, &perm), None);
    let transcript = parse_pane_screen(fixture("claude-325-transcript"));
    assert_eq!(prompt_suggestion(Agent::Claude, &transcript), None);
}
