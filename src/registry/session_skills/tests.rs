use std::fs;
use std::io::Write;
use std::path::Path;

use serde_json::json;

use super::*;
use crate::registry::store::SessionDir;

fn write_row(root: &Path, id: &str, agent: &str, config_dir: Option<&Path>) {
    let dir = SessionDir::legacy(root);
    fs::create_dir_all(dir.row(id).parent().unwrap()).unwrap();
    let mut row = json!({
        "sessionId": id,
        "agent": agent,
        "status": "idle",
    });
    if let Some(cfg) = config_dir {
        row["configDir"] = json!(cfg.to_string_lossy());
    }
    fs::write(dir.row(id), serde_json::to_string(&row).unwrap()).unwrap();
}

fn write_transcript(config_dir: &Path, project_dir: &str, id: &str, lines: &[serde_json::Value]) {
    let dir = config_dir.join("projects").join(project_dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{id}.jsonl"));
    let mut file = fs::File::create(path).unwrap();
    for line in lines {
        writeln!(file, "{}", serde_json::to_string(line).unwrap()).unwrap();
    }
}

#[test]
fn reads_initial_and_incremental_skill_listings() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("state");
    let cfg = tmp.path().join("claude-cfg");
    write_row(&root, "sess-1", "claude", Some(&cfg));
    write_transcript(
        &cfg,
        "-tmp-example-project",
        "sess-1",
        &[
            json!({"type": "user", "message": {"role": "user", "content": "hello"}}),
            json!({
                "type": "attachment",
                "attachment": {
                    "type": "skill_listing",
                    "isInitial": true,
                    "skillCount": 3,
                    "names": ["alpha", "beta:check", "gamma"],
                    "content": "- alpha: First skill: handles colons\n  Second line ignored\n- beta:check: 日本語の説明: テスト\n- - bullet inside description\n- gamma:"
                }
            }),
            json!({
                "type": "attachment",
                "attachment": {
                    "type": "skill_listing",
                    "isInitial": false,
                    "skillCount": 2,
                    "names": ["delta", "alpha"],
                    "content": "- delta: Added later in the session.\n- alpha: Updated description."
                }
            }),
        ],
    );

    let skills = session_skills(&root, "sess-1").unwrap();
    assert_eq!(
        skills,
        vec![
            SkillEntry {
                name: "alpha".to_string(),
                description: "Updated description.".to_string(),
            },
            SkillEntry {
                name: "beta:check".to_string(),
                description: "日本語の説明: テスト".to_string(),
            },
            SkillEntry {
                name: "gamma".to_string(),
                description: String::new(),
            },
            SkillEntry {
                name: "delta".to_string(),
                description: "Added later in the session.".to_string(),
            },
        ]
    );
}

#[test]
fn second_initial_listing_replaces_previous_list() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("state");
    let cfg = tmp.path().join("claude-cfg");
    write_row(&root, "sess-2", "claude", Some(&cfg));
    write_transcript(
        &cfg,
        "-tmp-proj",
        "sess-2",
        &[
            json!({
                "type": "attachment",
                "attachment": {
                    "type": "skill_listing",
                    "isInitial": true,
                    "names": ["old-one"],
                    "content": "- old-one: Replaced later."
                }
            }),
            json!({
                "type": "attachment",
                "attachment": {
                    "type": "skill_listing",
                    "isInitial": true,
                    "names": ["new-one"],
                    "content": "- new-one: Fresh listing."
                }
            }),
        ],
    );

    let skills = session_skills(&root, "sess-2").unwrap();
    assert_eq!(
        skills,
        vec![SkillEntry {
            name: "new-one".to_string(),
            description: "Fresh listing.".to_string(),
        }]
    );
}

#[test]
fn fallback_parsing_and_truncation_and_malformed_records() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("state");
    let cfg = tmp.path().join("claude-cfg");
    write_row(&root, "sess-3", "claude", Some(&cfg));
    let long_desc = "a".repeat(300);
    let content = format!("- sample: {long_desc}\n- second: ok");
    write_transcript(
        &cfg,
        "-tmp-proj",
        "sess-3",
        &[
            json!({"type": "attachment", "attachment": {"type": "other", "names": ["skip"]}}),
            json!({"type": "attachment", "attachment": {"type": "skill_listing", "names": "bad"}}),
            json!({
                "type": "attachment",
                "attachment": {
                    "type": "skill_listing",
                    "content": content,
                    "digests": ["deadbeef"],
                    "listedServers": [{"id": "secret"}]
                }
            }),
        ],
    );

    let skills = session_skills(&root, "sess-3").unwrap();
    assert_eq!(skills.len(), 2);
    assert_eq!(skills[0].name, "sample");
    assert_eq!(skills[0].description.chars().count(), MAX_DESC_CHARS);
    assert!(skills[0].description.ends_with('…'));
    assert_eq!(skills[1].name, "second");
    assert_eq!(skills[1].description, "ok");
}

#[test]
fn rejects_bad_id_and_returns_empty_for_other_agents_or_missing_logs() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("state");
    let cfg = tmp.path().join("claude-cfg");
    assert!(session_skills(&root, "../bad").is_err());

    write_row(&root, "codex-1", "codex", Some(&cfg));
    assert_eq!(session_skills(&root, "codex-1").unwrap(), vec![]);

    write_row(&root, "no-cfg", "claude", None);
    assert_eq!(session_skills(&root, "no-cfg").unwrap(), vec![]);

    write_row(&root, "no-log", "claude", Some(&cfg));
    assert_eq!(session_skills(&root, "no-log").unwrap(), vec![]);

    assert_eq!(session_skills(&root, "missing").unwrap(), vec![]);
}

fn write_large_transcript(path: &Path, head: &serde_json::Value, tail: &serde_json::Value) {
    let mut file = fs::File::create(path).unwrap();
    writeln!(file, "{}", serde_json::to_string(head).unwrap()).unwrap();
    let filler = format!(
        "{{\"type\":\"progress\",\"text\":\"{}\"}}\n",
        "x".repeat(1024)
    );
    for _ in 0..17_000 {
        file.write_all(filler.as_bytes()).unwrap();
    }
    writeln!(file, "{}", serde_json::to_string(tail).unwrap()).unwrap();
}

#[test]
fn scans_head_and_tail_of_large_transcript() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("large.jsonl");
    let initial = json!({
        "type": "attachment",
        "attachment": {
            "type": "skill_listing",
            "isInitial": true,
            "names": ["head-skill", "shared-skill"],
            "content": "- head-skill: Found in the head slice.\n- shared-skill: Head version."
        }
    });
    let tail = json!({
        "type": "attachment",
        "attachment": {
            "type": "skill_listing",
            "isInitial": false,
            "names": ["shared-skill", "tail-skill"],
            "content": "- shared-skill: Tail version.\n- tail-skill: Found in the tail slice."
        }
    });
    write_large_transcript(&path, &initial, &tail);

    let skills = read_skills_from_transcript_until(&path, None);
    assert_eq!(
        skills,
        vec![
            SkillEntry {
                name: "head-skill".to_string(),
                description: "Found in the head slice.".to_string(),
            },
            SkillEntry {
                name: "shared-skill".to_string(),
                description: "Tail version.".to_string(),
            },
            SkillEntry {
                name: "tail-skill".to_string(),
                description: "Found in the tail slice.".to_string(),
            },
        ]
    );
}

#[test]
fn tail_initial_listing_replaces_head_listing() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("large-reset.jsonl");
    let initial = json!({
        "type": "attachment",
        "attachment": {
            "type": "skill_listing",
            "isInitial": true,
            "names": ["head-skill"],
            "content": "- head-skill: Found in the head slice."
        }
    });
    let tail = json!({
        "type": "attachment",
        "attachment": {
            "type": "skill_listing",
            "isInitial": true,
            "names": ["tail-skill"],
            "content": "- tail-skill: Fresh listing in the tail slice."
        }
    });
    write_large_transcript(&path, &initial, &tail);

    let skills = read_skills_from_transcript_until(&path, None);
    assert_eq!(
        skills,
        vec![SkillEntry {
            name: "tail-skill".to_string(),
            description: "Fresh listing in the tail slice.".to_string(),
        }]
    );
}

#[test]
fn stops_immediately_when_deadline_has_passed() {
    let tmp = tempfile::tempdir().unwrap();
    let small_path = tmp.path().join("small.jsonl");
    let listing = json!({
        "type": "attachment",
        "attachment": {
            "type": "skill_listing",
            "isInitial": true,
            "names": ["alpha"],
            "content": "- alpha: Should not be scanned."
        }
    });
    fs::write(
        &small_path,
        format!("{}\n", serde_json::to_string(&listing).unwrap()),
    )
    .unwrap();
    let expired = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .unwrap_or_else(Instant::now);
    assert_eq!(
        read_skills_from_transcript_until(&small_path, Some(expired)),
        vec![]
    );

    let large_path = tmp.path().join("large-expired.jsonl");
    write_large_transcript(&large_path, &listing, &listing);
    assert_eq!(
        read_skills_from_transcript_until(&large_path, Some(expired)),
        vec![]
    );
}
