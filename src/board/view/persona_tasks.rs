//! Tasks a custom persona has worked on, read when the user opens 「担当したタスク」.

use serde::Serialize;

use crate::mail;
use crate::registry::{Context, machine_persona_record_keys};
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
    /// The persona folder or a hub's task directory could not be read (HTTP 500).
    Read(String),
}

/// The tasks across every hub of `ctx`'s repository that record the custom persona named by `key`
/// (either a pool key `file:<name>` or a record key `id`), newest `updatedAt` first, at most
/// `PERSONA_TASKS_LIMIT`. Does not depend on whether persona mode is on.
pub fn persona_tasks(ctx: &Context, key: &str) -> Result<Vec<PersonaTaskRow>, PersonaTasksError> {
    if key.starts_with("builtin:") {
        return Err(PersonaTasksError::BuiltIn);
    }
    let keys = machine_persona_record_keys(key).map_err(PersonaTasksError::Read)?;
    persona_tasks_with(ctx, &keys)
}

/// `persona_tasks` against already-resolved record keys, so tests do not have to touch the
/// machine's config.
pub(crate) fn persona_tasks_with(
    ctx: &Context,
    keys: &[String],
) -> Result<Vec<PersonaTaskRow>, PersonaTasksError> {
    if keys.iter().any(|key| key.starts_with("builtin:")) {
        return Err(PersonaTasksError::BuiltIn);
    }
    // The worktrees are listed here and not by `all_repo_hubs`, which reads a failed listing as no
    // worktrees: the hubs it would then miss would make a partial list look like the whole one.
    let worktrees = crate::kernel::identity::linked_worktrees(&ctx.repo.main)
        .map_err(|e| PersonaTasksError::Read(format!("cannot list the worktrees: {e}")))?;
    let hubs = mail::all_repo_hubs_among(&ctx.state, &ctx.repo, &worktrees);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::identity::RepoInfo;
    use crate::registry::persona_record_keys;
    use serde_json::json;

    fn ctx_for(root: &std::path::Path) -> Context {
        // A real checkout: the worktrees are listed, and a listing that fails is an error.
        let main = root.join("main");
        std::fs::create_dir_all(&main).unwrap();
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .current_dir(&main)
                .status()
                .unwrap()
                .success()
        );
        let repo = RepoInfo {
            main: main.to_string_lossy().to_string(),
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

    fn custom_folder() -> tempfile::TempDir {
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
        dir
    }

    #[test]
    fn matches_both_id_and_file_key_sorts_newest_first_and_refuses_builtins() {
        let sandbox = crate::testing::Sandbox::empty();
        let root = sandbox.state();
        std::fs::create_dir_all(&root).unwrap();
        let ctx = ctx_for(&root);
        let dir = custom_folder();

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
        let file_keys = persona_record_keys(dir.path().to_str(), "file:01.png").unwrap();
        let by_file = persona_tasks_with(&ctx, &file_keys).unwrap();
        let ids: Vec<&str> = by_file.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec!["t-a", "t-b", "t-old"]);

        // Looking up by id yields the exact same tasks.
        let id_keys = persona_record_keys(dir.path().to_str(), "kuri").unwrap();
        let by_id = persona_tasks_with(&ctx, &id_keys).unwrap();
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
        let literal_keys = persona_record_keys(dir.path().to_str(), "retired").unwrap();
        let literal = persona_tasks_with(&ctx, &literal_keys).unwrap();
        assert_eq!(literal.len(), 1);
        assert_eq!(literal[0].id, "t-retired");

        // Built-in keys are refused with BuiltIn.
        let builtin_keys = persona_record_keys(dir.path().to_str(), "builtin:0").unwrap();
        assert_eq!(
            persona_tasks_with(&ctx, &builtin_keys),
            Err(PersonaTasksError::BuiltIn)
        );
        assert_eq!(
            persona_tasks(&ctx, "builtin:0"),
            Err(PersonaTasksError::BuiltIn)
        );
    }

    #[test]
    fn truncates_to_the_limit_and_errors_on_corrupt_task_files() {
        let sandbox = crate::testing::Sandbox::empty();
        let root = sandbox.state();
        std::fs::create_dir_all(&root).unwrap();
        let ctx = ctx_for(&root);
        let dir = custom_folder();
        let keys = persona_record_keys(dir.path().to_str(), "kuri").unwrap();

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
        let rows = persona_tasks_with(&ctx, &keys).unwrap();
        assert_eq!(rows.len(), PERSONA_TASKS_LIMIT);
        assert_eq!(rows[0].id, format!("t{:03}", PERSONA_TASKS_LIMIT + 9));

        // Corrupt task file must error (500), never return an empty list.
        std::fs::write(root.join("tasks/acme-widget/broken.json"), "{oops").unwrap();
        assert!(matches!(
            persona_tasks_with(&ctx, &keys),
            Err(PersonaTasksError::Read(_))
        ));
    }

    #[test]
    fn resolves_while_mode_is_off_and_errors_when_persona_dir_cannot_be_read() {
        let dir = custom_folder();
        let sandbox = crate::testing::Sandbox::new(&json!({"personaDir": dir.path()}).to_string());
        let root = sandbox.state();
        std::fs::create_dir_all(&root).unwrap();
        // No `personas.json` in the state root at all: mode is off, yet key resolution still works.
        assert!(!root.join("personas.json").exists());
        let ctx = ctx_for(&root);
        write_task(
            &root,
            "acme-widget",
            "t1",
            "20261001T010000Z",
            task::Status::Done,
            &["file:01.png"],
        );
        write_task(
            &root,
            "acme-widget",
            "t2",
            "20261002T010000Z",
            task::Status::Done,
            &["kuri"],
        );
        let rows = persona_tasks(&ctx, "file:01.png").unwrap();
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec!["t2", "t1"]);
        drop(sandbox);

        // A configured personaDir that does not exist must return Read (500), not 200.
        let missing = tempfile::tempdir().unwrap().path().join("missing-personas");
        let sandbox = crate::testing::Sandbox::new(&json!({"personaDir": missing}).to_string());
        let root = sandbox.state();
        std::fs::create_dir_all(&root).unwrap();
        let ctx = ctx_for(&root);
        assert!(matches!(
            persona_tasks(&ctx, "file:01.png"),
            Err(PersonaTasksError::Read(_))
        ));
        // Built-in refusal still runs before touching the folder.
        assert_eq!(
            persona_tasks(&ctx, "builtin:0"),
            Err(PersonaTasksError::BuiltIn)
        );
    }

    #[test]
    fn a_checkout_whose_worktrees_cannot_be_listed_is_an_error_not_a_partial_list() {
        let _sandbox = crate::testing::Sandbox::empty();
        let root = _sandbox.state();
        std::fs::create_dir_all(&root).unwrap();
        let mut ctx = ctx_for(&root);
        ctx.repo.main = root.join("not-a-checkout").to_string_lossy().to_string();
        assert!(matches!(
            persona_tasks_with(&ctx, &["kuri".to_string()]),
            Err(PersonaTasksError::Read(_))
        ));
    }
}
