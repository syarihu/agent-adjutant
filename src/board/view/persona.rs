//! A persona as the board's documents carry it, and putting it on the rows that have one.
//!
//! Only looked up: nothing here assigns, so a poll never writes (an owner without a persona is
//! left without until a write path gives it one). While the mode is off nothing is attached.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;

use crate::mail::RepoHub;
use crate::registry::{
    Icon, Personas, PoolItem, persona_hub_owner, persona_owner_of_worker, persona_task_owner,
};

use super::state::TaskCard;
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

/// The personas of task cards. A card of a parent-task hub on the repository's board is keyed by
/// the hub that owns it (`owner_hub`), the others by `board_slug`: task ids are unique only per hub.
/// A done or cancelled card with no live assignment falls back to the last recorded custom persona
/// that the current pool still recognises, without a character.
pub(super) fn attach_to_tasks(cards: &mut [TaskCard], board_slug: &str, personas: &Personas) {
    if !personas.enabled {
        return;
    }
    for card in cards {
        let slug = card
            .owner_hub
            .as_ref()
            .map_or(board_slug, |hub| hub.slug.as_str());
        if let Some(item) = personas.of(&persona_task_owner(slug, &card.task.id)) {
            card.persona = Some(PersonaCard::of(item));
            card.persona_character = item
                .character
                .as_deref()
                .filter(|c| !c.trim().is_empty())
                .map(str::to_string);
        } else if matches!(
            card.task.status,
            crate::task::Status::Done | crate::task::Status::Cancelled
        ) && !card.task.personas.is_empty()
        {
            card.persona = card
                .task
                .personas
                .iter()
                .rev()
                .find_map(|key| personas.of_record(key))
                .map(PersonaCard::of);
            card.persona_character = None;
        } else {
            card.persona = None;
            card.persona_character = None;
        }
    }
}

/// The character of each of the personas whose pool keys are `shown`, for the personas that have
/// one. It is a document-level map and not a field of `PersonaCard`, so that a row, an inbox item
/// or a card of someone else never grows by it: only the dialogs that show a persona to the
/// person read it, and only for the personas that document shows.
pub(super) fn characters_of<'a>(
    personas: &Personas,
    shown: impl IntoIterator<Item = &'a str>,
) -> BTreeMap<String, String> {
    if !personas.enabled {
        return BTreeMap::new();
    }
    shown
        .into_iter()
        .filter_map(|key| Some((key.to_string(), personas.character_of_key(key)?.to_string())))
        .collect()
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

    fn card_of(id: &str, owner_hub: Option<&str>) -> TaskCard {
        let mut task = crate::task::Task::new(
            id.to_string(),
            crate::task::Kind::Start,
            "t".to_string(),
            crate::task::DoneWhen::Pr,
            "20261001T000000Z",
        );
        task.status = crate::task::Status::Dispatched;
        let mut card =
            super::super::state::with_records(vec![task], Vec::new(), Vec::new()).remove(0);
        card.owner_hub = owner_hub.map(|slug| super::super::state::OwnerHub {
            slug: slug.to_string(),
            key: None,
            human_col: None,
        });
        card
    }

    #[test]
    fn task_cards_get_the_persona_of_the_hub_that_owns_them_and_none_while_the_mode_is_off() {
        let assignments = json!({
            "task:acme-widget/t1": "builtin:3",
            "task:acme-widget-957/t1": "builtin:5",
        });
        let (_root, read) = books(assignments.clone(), true);
        let mut own = vec![card_of("t1", None), card_of("t2", None)];
        attach_to_tasks(&mut own, "acme-widget", &read);
        assert_eq!(
            own[0].persona.as_ref().map(|p| p.name.as_str()),
            Some("やかん")
        );
        assert!(own[1].persona.is_none());
        // A card of a parent-task hub is looked up under that hub's slug, not the repository's.
        let mut theirs = vec![card_of("t1", Some("acme-widget-957"))];
        attach_to_tasks(&mut theirs, "acme-widget", &read);
        let theirs_name = theirs[0].persona.as_ref().map(|p| p.name.clone());
        assert_ne!(theirs_name, Some("やかん".to_string()));
        assert!(theirs_name.is_some());
        let sent = serde_json::to_value(&own[1]).unwrap();
        assert!(sent.get("persona").is_none());

        let (_root, off) = books(assignments, false);
        let mut cards = vec![card_of("t1", None)];
        attach_to_tasks(&mut cards, "acme-widget", &off);
        assert!(cards[0].persona.is_none() && cards[0].persona_character.is_none());
    }

    #[test]
    fn characters_are_listed_only_for_the_shown_personas_that_have_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.resize(64, 0);
        for file in ["01.png", "02.png", "03.png"] {
            std::fs::write(dir.path().join(file), &png).unwrap();
        }
        std::fs::write(
            dir.path().join("personas.json"),
            json!([
                {"file": "01.png", "name": "くり", "character": "calm and brief"},
                {"file": "02.png", "name": "かや"},
                {"file": "03.png", "name": "みの", "character": "not shown"},
            ])
            .to_string(),
        )
        .unwrap();
        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join("personas.json"),
            json!({"enabled": true, "assignments": {
                "task:acme-widget/t1": "file:01.png",
                "task:acme-widget/t2": "file:02.png",
                "task:acme-widget/t3": "file:03.png",
            }})
            .to_string(),
        )
        .unwrap();
        let read = read_personas(root.path(), dir.path().to_str());
        let mut cards = vec![card_of("t1", None), card_of("t2", None)];
        attach_to_tasks(&mut cards, "acme-widget", &read);
        let shown = cards
            .iter()
            .filter_map(|c| c.persona.as_ref().map(|p| p.key.as_str()));
        let map = characters_of(&read, shown);
        assert_eq!(map.len(), 1, "{map:?}");
        assert_eq!(map["file:01.png"], "calm and brief");
        // A card carries its own, beside the persona and not in it; one without has no key.
        assert_eq!(
            cards[0].persona_character.as_deref(),
            Some("calm and brief")
        );
        assert_eq!(cards[1].persona_character, None);
        let sent = serde_json::to_value(&cards[0]).unwrap();
        assert!(sent["persona"].get("character").is_none());
        assert_eq!(sent["personaCharacter"], "calm and brief");
        assert!(
            serde_json::to_value(&cards[1])
                .unwrap()
                .get("personaCharacter")
                .is_none()
        );

        let off_root = tempfile::tempdir().unwrap();
        std::fs::write(
            off_root.path().join("personas.json"),
            json!({"enabled": false, "assignments": {}}).to_string(),
        )
        .unwrap();
        let off = read_personas(off_root.path(), dir.path().to_str());
        assert!(characters_of(&off, ["file:01.png"]).is_empty());
    }

    #[test]
    fn a_custom_image_is_an_url_under_the_icon_route_and_a_built_in_one_is_a_shape() {
        let custom = PoolItem {
            key: "file:01.png".to_string(),
            id: None,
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

    #[test]
    fn done_and_cancelled_cards_fall_back_to_the_last_matching_recorded_persona_without_character()
    {
        let dir = tempfile::tempdir().unwrap();
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.resize(64, 0);
        for file in ["01.png", "02.png"] {
            std::fs::write(dir.path().join(file), &png).unwrap();
        }
        std::fs::write(
            dir.path().join("personas.json"),
            json!([
                {"file": "01.png", "id": "kuri", "name": "くり", "character": "calm"},
                {"file": "02.png", "name": "かや", "character": "brisk"},
            ])
            .to_string(),
        )
        .unwrap();
        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join("personas.json"),
            json!({"enabled": true, "assignments": {
                "task:acme-widget/live": "file:02.png",
            }})
            .to_string(),
        )
        .unwrap();
        let read = read_personas(root.path(), dir.path().to_str());

        let card_with = |id: &str, status: crate::task::Status, recorded: &[&str]| {
            let mut card = card_of(id, None);
            card.task.status = status;
            card.task.personas = recorded.iter().map(|s| s.to_string()).collect();
            card
        };
        let mut cards = vec![
            // Done: last matching key wins (skipping an unknown trailing key).
            card_with(
                "done1",
                crate::task::Status::Done,
                &["kuri", "file:02.png", "gone"],
            ),
            // Cancelled: falls back to id key too.
            card_with("canc1", crate::task::Status::Cancelled, &["kuri"]),
            // Still in progress with no live assignment: does not use recorded personas.
            card_with("open1", crate::task::Status::Dispatched, &["kuri"]),
            // Built-in record key never matches.
            card_with("done2", crate::task::Status::Done, &["builtin:0"]),
            // Live assignment still wins even on a done card, and keeps its character.
            card_with("live", crate::task::Status::Done, &["kuri"]),
        ];
        attach_to_tasks(&mut cards, "acme-widget", &read);

        assert_eq!(
            cards[0].persona.as_ref().map(|p| p.name.as_str()),
            Some("かや")
        );
        assert_eq!(cards[0].persona_character, None);
        assert_eq!(
            cards[1].persona.as_ref().map(|p| p.name.as_str()),
            Some("くり")
        );
        assert_eq!(cards[1].persona_character, None);
        assert!(cards[2].persona.is_none());
        assert!(cards[3].persona.is_none());
        assert_eq!(
            cards[4].persona.as_ref().map(|p| p.name.as_str()),
            Some("かや")
        );
        assert_eq!(cards[4].persona_character.as_deref(), Some("brisk"));
    }
}
