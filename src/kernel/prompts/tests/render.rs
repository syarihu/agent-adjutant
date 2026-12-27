//! Rendering a procedure: finding it by name, the frontmatter, the description, and where the
//! arguments land.

use crate::kernel::prompts::*;

#[test]
fn every_prompt_has_a_description_for_the_listing() {
    for prompt in &PROMPTS {
        let description = description(prompt);
        assert!(!description.is_empty(), "{}", prompt.name);
        assert_ne!(
            description, prompt.name,
            "{} has no frontmatter description",
            prompt.name
        );
    }
}

#[test]
fn the_frontmatter_never_reaches_the_reader() {
    for prompt in &PROMPTS {
        let body = render(prompt, "");
        assert!(!body.starts_with("---"), "{}", prompt.name);
        assert!(!body.contains("allowed-tools:"), "{}", prompt.name);
    }
}

#[test]
fn arguments_land_where_the_procedure_expects_them() {
    let report = find("adj-report").unwrap();
    assert!(
        report.raw_content.contains("$ARGUMENTS"),
        "adj-report has nowhere to put what the worker found"
    );
    let rendered = render(report, "検索結果の画像が縦に潰れる");
    assert!(rendered.contains("検索結果の画像が縦に潰れる"));
    assert!(!rendered.contains("$ARGUMENTS"));
}

#[test]
fn a_body_with_no_frontmatter_is_left_alone() {
    let (fields, body) = strip_frontmatter("# heading\n\ntext\n");
    assert!(fields.is_empty());
    assert_eq!(body, "# heading\n\ntext\n");
}

#[test]
fn an_unterminated_frontmatter_is_not_swallowed() {
    let (fields, body) = strip_frontmatter("---\ndescription: x\n# heading\n");
    assert!(fields.is_empty());
    assert!(body.starts_with("---"));
}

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
