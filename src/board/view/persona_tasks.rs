//! Tasks a custom persona has worked on, read when the user opens 「担当したタスク」.

use serde::Serialize;

use crate::mail;
use crate::registry::{Context, Personas, read_machine_personas};
use crate::task;

/// The most tasks returned by `GET /api/personas/tasks`.
pub const PERSONA_TASKS_LIMIT: usize = 100;

/// One task in the `GET /api/personas/tasks` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonaTaskRow {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub status: task::Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pr: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Why `persona_tasks` could not answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersonaTasksError {
    /// Built-in personas are not recorded on tasks (HTTP 400).
    BuiltIn,
    /// A hub's task directory could not be read (HTTP 500).
    Read(String),
}

/// The tasks across every hub of `ctx`'s repository that record the custom persona named by `key`
/// (either a pool key `file:<name>` or a record key `id`), newest `updatedAt` first, at most
/// `PERSONA_TASKS_LIMIT`.
pub fn persona_tasks(ctx: &Context, key: &str) -> Result<Vec<PersonaTaskRow>, PersonaTasksError> {
    let personas = read_machine_personas(&ctx.state);
    persona_tasks_with(ctx, key, &personas)
}

/// `persona_tasks` against an already-loaded `Personas`, so tests do not have to touch the
/// machine's config.
pub(crate) fn persona_tasks_with(
    ctx: &Context,
    key: &str,
    personas: &Personas,
) -> Result<Vec<PersonaTaskRow>, PersonaTasksError> {
    if key.starts_with("builtin:") {
        return Err(PersonaTasksError::BuiltIn);
    }
    let keys = matching_keys(key, personas);
    let hubs = mail::all_repo_hubs(&ctx.state, &ctx.repo);
    let mut rows = Vec::new();
    for hub in hubs {
        let tasks = task::list_checked(&ctx.state, &hub.slug).map_err(PersonaTasksError::Read)?;
        for t in tasks {
            if t.personas.iter().any(|recorded| keys.contains(recorded)) {
                rows.push(PersonaTaskRow {
                    id: t.id,
                    slug: hub.slug.clone(),
                    title: t.title,
                    status: t.status,
                    issue_url: t.issue_url,
                    pr: t.pr,
                    created_at: t.created_at,
                    updated_at: t.updated_at,
                });
            }
        }
    }
    rows.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| a.id.cmp(&b.id))
            .then_with(|| a.slug.cmp(&b.slug))
    });
    rows.truncate(PERSONA_TASKS_LIMIT);
    Ok(rows)
}

/// Resolve `key` into the set of recorded keys to match: if the pool knows an item for `key`,
/// match both its `id` (when set) and its `file:` pool key so history survives adding an `id` or
/// renaming the file; otherwise match `key` literally.
fn matching_keys(key: &str, personas: &Personas) -> Vec<String> {
    if let Some(item) = personas.of_record(key) {
        let mut keys = vec![item.key.clone()];
        if let Some(id) = &item.id
            && !keys.contains(id)
        {
            keys.push(id.clone());
        }
        keys
    } else {
        vec![key.to_string()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::identity::RepoInfo;
    use crate::registry::read_personas;
    use serde_json::json;

    fn ctx_for(root: &std::path::Path) -> Context {
        let repo = RepoInfo {
            main: "/tmp/acme-widget".to_string(),
            nwo: "acme/widget".to_string(),
            repo: "widget".to_string(),
            hub: None,
            slug: "acme-widget".to_string(),
            hub_name: "adjutant-acme-widget".to_string(),
            nwo_source: "dirname",
        };
        crate::registry::context_at(repo, root.to_path_buf()).unwrap()
    }

    fn write_task(
        root: &std::path::Path,
        slug: &str,
        id: &str,
        updated_at: &str,
        status: task::Status,
        personas: &[&str],
    ) {
        let mut t = task::Task::new(
            id.to_string(),
            task::Kind::Start,
            format!("title-{id}"),
            task::DoneWhen::Pr,
            "20261001T000000Z",
        );
        t.status = status;
        t.updated_at = updated_at.to_string();
        t.personas = personas.iter().map(|s| s.to_string()).collect();
        let dir = root.join("tasks").join(slug);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(format!("{id}.json")),
            serde_json::to_string(&t).unwrap(),
        )
        .unwrap();
    }

    fn custom_personas(root: &std::path::Path) -> (tempfile::TempDir, Personas) {
        let dir = tempfile::tempdir().unwrap();
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.resize(64, 0);
        for file in ["01.png", "02.png"] {
            std::fs::write(dir.path().join(file), &png).unwrap();
        }
        std::fs::write(
            dir.path().join("personas.json"),
            json!([
                {"file": "01.png", "id": "kuri", "name": "くり"},
                {"file": "02.png", "name": "かや"},
            ])
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            root.join("personas.json"),
            json!({"enabled": true, "assignments": {}}).to_string(),
        )
        .unwrap();
        let personas = read_personas(root, dir.path().to_str());
        (dir, personas)
    }

    #[test]
    fn matches_both_id_and_file_key_sorts_newest_first_and_refuses_builtins() {
        let _sandbox = crate::testing::Sandbox::empty();
        let root = _sandbox.state();
        std::fs::create_dir_all(&root).unwrap();
        let ctx = ctx_for(&root);
        let (_dir, personas) = custom_personas(&root);

        write_task(
            &root,
            "acme-widget",
            "t-old",
            "20261001T010000Z",
            task::Status::Done,
            &["file:01.png"],
        );
        write_task(
            &root,
            "acme-widget",
            "t-b",
            "20261002T010000Z",
            task::Status::Dispatched,
            &["kuri"],
        );
        write_task(
            &root,
            "acme-widget",
            "t-a",
            "20261002T010000Z",
            task::Status::Cancelled,
            &["kuri"],
        );
        write_task(
            &root,
            "acme-widget",
            "t-other",
            "20261003T010000Z",
            task::Status::Done,
            &["file:02.png"],
        );

        // Looking up by file key matches both `file:01.png` and `kuri`.
        let by_file = persona_tasks_with(&ctx, "file:01.png", &personas).unwrap();
        let ids: Vec<&str> = by_file.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec!["t-a", "t-b", "t-old"]);

        // Looking up by id yields the exact same tasks.
        let by_id = persona_tasks_with(&ctx, "kuri", &personas).unwrap();
        assert_eq!(by_id, by_file);

        // An unknown key still matches literally.
        write_task(
            &root,
            "acme-widget",
            "t-retired",
            "20261004T010000Z",
            task::Status::Done,
            &["retired"],
        );
        let literal = persona_tasks_with(&ctx, "retired", &personas).unwrap();
        assert_eq!(literal.len(), 1);
        assert_eq!(literal[0].id, "t-retired");

        // Built-in keys are refused with BuiltIn.
        assert_eq!(
            persona_tasks_with(&ctx, "builtin:0", &personas),
            Err(PersonaTasksError::BuiltIn)
        );
    }

    #[test]
    fn truncates_to_the_limit_and_errors_on_corrupt_task_files() {
        let _sandbox = crate::testing::Sandbox::empty();
        let root = _sandbox.state();
        std::fs::create_dir_all(&root).unwrap();
        let ctx = ctx_for(&root);
        let (_dir, personas) = custom_personas(&root);

        for i in 0..(PERSONA_TASKS_LIMIT + 10) {
            write_task(
                &root,
                "acme-widget",
                &format!("t{i:03}"),
                &format!("20261001T00{:02}{:02}Z", i / 60, i % 60),
                task::Status::Done,
                &["kuri"],
            );
        }
        let rows = persona_tasks_with(&ctx, "kuri", &personas).unwrap();
        assert_eq!(rows.len(), PERSONA_TASKS_LIMIT);
        assert_eq!(rows[0].id, format!("t{:03}", PERSONA_TASKS_LIMIT + 9));

        // Corrupt task file must error (500), never return an empty list.
        std::fs::write(root.join("tasks/acme-widget/broken.json"), "{oops").unwrap();
        assert!(matches!(
            persona_tasks_with(&ctx, "kuri", &personas),
            Err(PersonaTasksError::Read(_))
        ));
    }
}
