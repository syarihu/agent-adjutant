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

#[test]
fn scans_head_and_tail_of_large_transcript() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("large.jsonl");
    let mut file = fs::File::create(&path).unwrap();
    let initial = json!({
        "type": "attachment",
        "attachment": {
            "type": "skill_listing",
            "isInitial": true,
            "names": ["head-skill"],
            "content": "- head-skill: Found in the head slice."
        }
    });
    writeln!(file, "{}", serde_json::to_string(&initial).unwrap()).unwrap();
    let filler = format!(
        "{{\"type\":\"progress\",\"text\":\"{}\"}}\n",
        "x".repeat(1024)
    );
    for _ in 0..17_000 {
        file.write_all(filler.as_bytes()).unwrap();
    }
    let tail = json!({
        "type": "attachment",
        "attachment": {
            "type": "skill_listing",
            "isInitial": false,
            "names": ["tail-skill"],
            "content": "- tail-skill: Found in the tail slice."
        }
    });
    writeln!(file, "{}", serde_json::to_string(&tail).unwrap()).unwrap();
    drop(file);

    let skills = read_skills_from_transcript(&path);
    assert_eq!(
        skills,
        vec![
            SkillEntry {
                name: "head-skill".to_string(),
                description: "Found in the head slice.".to_string(),
            },
            SkillEntry {
                name: "tail-skill".to_string(),
                description: "Found in the tail slice.".to_string(),
            },
        ]
    );
}
