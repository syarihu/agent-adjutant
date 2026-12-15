//! A persona as the board's documents carry it, and putting it on the rows that have one.
//!
//! Only looked up: nothing here assigns, so a poll never writes (an owner without a persona is
//! left without until a write path gives it one). While the mode is off nothing is attached.

use std::path::Path;

use serde::Serialize;

use crate::mail::RepoHub;
use crate::registry::{
    Icon, Personas, PoolItem, persona_hub_owner, persona_owner_of_worker, persona_task_owner,
};

use super::work::WorkRepo;

/// `persona` on a row, a hub or an inbox item. `key` is the pool item's, so the page can tell
/// two names apart; it addresses nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonaCard {
    pub key: String,
    pub name: String,
    pub name_en: String,
    pub icon: PersonaIcon,
}

/// Either what the page draws (`shape` and `color`) or an image of the person's own folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum PersonaIcon {
    Shape {
        shape: &'static str,
        color: &'static str,
    },
    Image {
        url: String,
    },
}

impl PersonaCard {
    pub fn of(item: &PoolItem) -> PersonaCard {
        PersonaCard {
            key: item.key.clone(),
            name: item.name.clone(),
            name_en: item.name_en.clone(),
            icon: match &item.icon {
                Icon::Shape { shape, color } => PersonaIcon::Shape { shape, color },
                // The key is `file:<plain file name>`, which needs no escaping in a path segment.
                Icon::File { .. } => PersonaIcon::Image {
                    url: format!("/api/personas/icon/{}", item.key),
                },
            },
        }
    }
}

/// What the work document says about the mode when there is something to say: it is on, or the
/// record or the person's folder could not be read. Left out of the document otherwise.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonaStatus {
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl PersonaStatus {
    pub fn of(personas: &Personas) -> PersonaStatus {
        PersonaStatus {
            enabled: personas.enabled,
            error: personas.error.clone(),
            warnings: personas.warnings.clone(),
        }
    }

    pub fn is_quiet(&self) -> bool {
        !self.enabled && self.error.is_none()
    }
}

fn card_for(personas: &Personas, owner: &str) -> Option<PersonaCard> {
    personas.of(owner).map(PersonaCard::of)
}

/// The hubs' own personas and the senders' of what waits in their inboxes.
pub(super) fn attach_to_hubs(hubs: &mut [RepoHub], personas: &Personas) {
    if !personas.enabled {
        return;
    }
    for hub in hubs {
        hub.persona = card_for(personas, &persona_hub_owner(&hub.slug))
            .and_then(|card| serde_json::to_value(card).ok());
        for item in &mut hub.inbox {
            // A message with no `sender-key` (an older one, or one from outside a worktree) gets
            // none: guessing from its worktree would name whoever has the directory now.
            item.persona = item
                .sender_key
                .as_deref()
                .and_then(|key| card_for(personas, key))
                .and_then(|card| serde_json::to_value(card).ok());
        }
    }
}

/// The personas of one repository's rows and parent-task hub sessions.
pub(super) fn attach_to_work(repo: &mut WorkRepo, personas: &Personas) {
    if !personas.enabled {
        return;
    }
    let nwo = repo.nwo.clone();
    for row in &mut repo.rows {
        let owner = if row.session.kind == "hub" {
            Some(persona_hub_owner(&row.board))
        } else if let Some(task) = &row.session.task {
            Some(persona_task_owner(&row.board, task))
        } else {
            persona_owner_of_worker(&nwo, Path::new(&row.session.worktree))
        };
        row.persona = owner.and_then(|owner| card_for(personas, &owner));
    }
    for hub in &mut repo.hub_sessions {
        hub.persona = card_for(personas, &persona_hub_owner(&hub.board));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mail::InboxItem;
    use crate::registry::read_personas;
    use serde_json::json;

    fn books(assignments: serde_json::Value, enabled: bool) -> (tempfile::TempDir, Personas) {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join("personas.json"),
            json!({"enabled": enabled, "assignments": assignments}).to_string(),
        )
        .unwrap();
        let read = read_personas(root.path(), None);
        (root, read)
    }

    fn session(id: &str, kind: &str, task: Option<&str>) -> crate::board::Session {
        serde_json::from_value(json!({
            "id": id, "kind": kind, "agent": "claude", "terminal": {"backend": "tmux"},
            "worktree": format!("/w/{id}"), "task": task, "present": true, "stale": false,
        }))
        .unwrap()
    }

    fn repo(rows: Vec<super::super::work::WorkRow>) -> WorkRepo {
        WorkRepo {
            nwo: "acme/widget".to_string(),
            carrier: "acme-widget".to_string(),
            hubs: Vec::new(),
            parents: Vec::new(),
            rows,
            hub_sessions: Vec::new(),
            turns: Vec::new(),
            error: None,
        }
    }

    fn row(board: &str, s: crate::board::Session) -> super::super::work::WorkRow {
        super::super::work::WorkRow {
            board: board.to_string(),
            session: s,
            task: None,
            persona: None,
        }
    }

    #[test]
    fn rows_get_the_persona_of_their_task_or_hub_and_never_one_by_worktree() {
        let (_root, read) = books(
            json!({
                "task:acme-widget/t1": "builtin:3",
                "hub:acme-widget": "builtin:0",
                "task:acme-widget/other": "builtin:5",
            }),
            true,
        );
        let mut r = repo(vec![
            row("acme-widget", session("worker-a", "worker", Some("t1"))),
            row("acme-widget", session("hub", "hub", None)),
            // Same worktree name as a name above, different task: not given t1's persona.
            row("acme-widget", session("worker-b", "worker", Some("t9"))),
            // No task and no saved session in /w/worker-c: nothing to key by.
            row("acme-widget", session("worker-c", "worker", None)),
        ]);
        attach_to_work(&mut r, &read);
        let name = |i: usize| r.rows[i].persona.as_ref().map(|p| p.name.as_str());
        assert_eq!(name(0), Some("やかん"));
        assert_eq!(name(1), Some("どんぐり"));
        assert_eq!(name(2), None);
        assert_eq!(name(3), None);
    }

    #[test]
    fn nothing_is_attached_while_the_mode_is_off_and_the_document_stays_quiet() {
        let (_root, read) = books(json!({"hub:acme-widget": "builtin:0"}), false);
        let mut r = repo(vec![row("acme-widget", session("hub", "hub", None))]);
        attach_to_work(&mut r, &read);
        assert!(r.rows[0].persona.is_none());
        assert!(PersonaStatus::of(&read).is_quiet());
        let doc = serde_json::to_value(&r.rows[0]).unwrap();
        assert!(doc.get("persona").is_none());
    }

    #[test]
    fn an_unreadable_record_is_said_and_shows_no_name() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("personas.json"), "{oops").unwrap();
        let read = read_personas(root.path(), None);
        let status = PersonaStatus::of(&read);
        assert!(!status.is_quiet() && status.error.is_some());
    }

    #[test]
    fn an_inbox_item_shows_its_sender_by_the_sender_key_and_an_old_one_shows_none() {
        let (_root, read) = books(
            json!({"worker:abc": "builtin:2", "hub:acme-widget": "builtin:1"}),
            true,
        );
        let item = |sender_key: Option<&str>| InboxItem {
            name: "m".to_string(),
            subject: "s".to_string(),
            kind: "report".to_string(),
            from: "dashboard".to_string(),
            worktree: Some("/w/worker-a".to_string()),
            at: None,
            seen: false,
            counted: true,
            sender_key: sender_key.map(str::to_string),
            persona: None,
        };
        let mut hubs = vec![
            serde_json::from_value::<RepoHub>(json!({
                "id": "hub", "parent": false, "key": null, "name": "h", "slug": "acme-widget",
                "state": {"present": true, "stale": false, "pid": null, "startedAt": null},
                "inboxCount": 2,
            }))
            .unwrap(),
        ];
        hubs[0].inbox = vec![
            item(Some("worker:abc")),
            item(None),
            item(Some("worker:gone")),
        ];
        attach_to_hubs(&mut hubs, &read);
        assert_eq!(hubs[0].persona.as_ref().unwrap()["name"], "つらら");
        assert_eq!(hubs[0].inbox[0].persona.as_ref().unwrap()["name"], "すずり");
        assert!(hubs[0].inbox[1].persona.is_none());
        assert!(hubs[0].inbox[2].persona.is_none());
        // `from` is what the sender wrote and the raw key is not sent to the page.
        let sent = serde_json::to_value(&hubs[0].inbox[0]).unwrap();
        assert_eq!(sent["from"], "dashboard");
        assert!(sent.get("senderKey").is_none() && sent.get("sender_key").is_none());
    }

    #[test]
    fn a_custom_image_is_an_url_under_the_icon_route_and_a_built_in_one_is_a_shape() {
        let custom = PoolItem {
            key: "file:01.png".to_string(),
            name: "くり".to_string(),
            name_en: "Kuri".to_string(),
            character: None,
            icon: Icon::File {
                file: "01.png".to_string(),
            },
        };
        assert_eq!(
            serde_json::to_value(PersonaCard::of(&custom)).unwrap(),
            json!({"key": "file:01.png", "name": "くり", "nameEn": "Kuri",
                   "icon": {"url": "/api/personas/icon/file:01.png"}})
        );
        let built_in = crate::registry::persona_pool(None).items.remove(0);
        let card = serde_json::to_value(PersonaCard::of(&built_in)).unwrap();
        assert_eq!(card["icon"], json!({"shape": "circle", "color": "red"}));
    }
}
