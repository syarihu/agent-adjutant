use super::*;
use std::collections::HashMap;

fn worktree(record: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".claude")).unwrap();
    std::fs::write(dir.path().join(".claude/adjutant-worker.json"), record).unwrap();
    dir
}

#[test]
fn absent_kept_and_cannot_tell_are_three_answers() {
    let kept = r#"{"pid": 7, "psStarted": "then", "roles": {"selfReview": "codex"}}"#;
    let running = || ProcessTable::fixed(Some(HashMap::from([(7, "then".to_string())])));
    let empty = tempfile::tempdir().unwrap();
    assert_eq!(
        worker_choices(&running(), empty.path()),
        WorkerChoices::Absent
    );

    let dir = worktree(kept);
    assert_eq!(
        worker_choices(&running(), dir.path()),
        WorkerChoices::Kept(ChosenRoles::from([(
            crate::kernel::config::RoleKey::SelfReview,
            "codex".to_string()
        )]))
    );
    // Nothing runs under the pid.
    let gone = ProcessTable::fixed(Some(HashMap::new()));
    assert_eq!(worker_choices(&gone, dir.path()), WorkerChoices::Absent);
    // The processes cannot be listed.
    assert_eq!(
        worker_choices(&ProcessTable::fixed(None), dir.path()),
        WorkerChoices::CannotTell
    );

    for record in ["not json", r#"{"roles": {"selfReview": "codex"}}"#] {
        let dir = worktree(record);
        assert_eq!(
            worker_choices(&running(), dir.path()),
            WorkerChoices::CannotTell,
            "{record}"
        );
    }
}
