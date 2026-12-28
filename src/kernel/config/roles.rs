//! `roles`: which registered agent does each role, and which level said so.
//!
//! Walked from the most specific level: the board's choice, the repository's entry, `defaults`,
//! the top level. At one level the name in `roles` comes before the role's older key, and an
//! older key at a more specific level comes before a name at a less specific one, so that a
//! config without `roles` means what it always did.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{Map, Value};

use super::{RoleChoices, pick_level};

/// What `roles` names an agent for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RoleKey {
    Hub,
    Worker,
    SelfReview,
}

impl RoleKey {
    pub const ALL: [RoleKey; 3] = [RoleKey::Hub, RoleKey::Worker, RoleKey::SelfReview];

    pub fn as_str(self) -> &'static str {
        match self {
            RoleKey::Hub => "hub",
            RoleKey::Worker => "worker",
            RoleKey::SelfReview => "selfReview",
        }
    }

    /// The key that says what starts the role without `roles`, then the one that says what
    /// reopens it. The self-review has only the first.
    fn legacy_keys(self) -> &'static [&'static str] {
        match self {
            RoleKey::Hub => &["hubRunner", "hubResumeRunner"],
            RoleKey::Worker => &["agentRunner", "agentResumeRunner"],
            RoleKey::SelfReview => &["reviewEngine"],
        }
    }
}

/// Where a choice was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RoleSource {
    Board,
    Repository,
    Defaults,
    TopLevel,
    /// Named for one start, by `--agent` or a task's record.
    Start,
}

impl RoleSource {
    pub fn describe(self) -> &'static str {
        match self {
            RoleSource::Board => "the board",
            RoleSource::Repository => "this repository's entry",
            RoleSource::Defaults => "defaults",
            RoleSource::TopLevel => "the top level",
            RoleSource::Start => "this start",
        }
    }

    /// What stands before a key of this level in a warning, as for the other settings.
    fn place(self) -> &'static str {
        match self {
            RoleSource::Repository => "this repository: ",
            RoleSource::Defaults => "defaults: ",
            RoleSource::Board | RoleSource::TopLevel | RoleSource::Start => "",
        }
    }
}

/// One of the older keys and the level its value comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OlderKey {
    pub key: &'static str,
    pub level: RoleSource,
}

/// The choice made for one role.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleChoice {
    /// The agent's name. For a value that is not a name, its JSON text.
    pub name: String,
    pub source: RoleSource,
    /// The older keys that are set and not in effect because of this choice.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub set_aside: Vec<OlderKey>,
    /// Why the value cannot name an agent at all. It is refused at a start rather than passed
    /// over, which would start an agent nobody asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unusable: Option<String>,
}

/// What was chosen per role; `None` leaves the role to the older keys and the built-in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Roles {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hub: Option<RoleChoice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker: Option<RoleChoice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub self_review: Option<RoleChoice>,
    /// The older key that would have its say per role where nothing else chose, for what
    /// shows where the command in force comes from. Never part of what `adj config` prints.
    #[serde(skip)]
    pub older: BTreeMap<RoleKey, OlderKey>,
    /// Why the board's choices cannot be read, naming the file.
    #[serde(skip)]
    pub unreadable: Option<String>,
    /// Set when an agent was named for the hub for one start: what was chosen for it before,
    /// `None` inside when nothing was.
    #[serde(skip)]
    pub hub_before_start: Option<Option<String>>,
}

impl Roles {
    pub fn get(&self, role: RoleKey) -> Option<&RoleChoice> {
        match role {
            RoleKey::Hub => self.hub.as_ref(),
            RoleKey::Worker => self.worker.as_ref(),
            RoleKey::SelfReview => self.self_review.as_ref(),
        }
    }

    pub(super) fn get_mut(&mut self, role: RoleKey) -> Option<&mut RoleChoice> {
        match role {
            RoleKey::Hub => self.hub.as_mut(),
            RoleKey::Worker => self.worker.as_mut(),
            RoleKey::SelfReview => self.self_review.as_mut(),
        }
    }

    /// The names chosen for those of `roles` that have a choice: what a session started now is
    /// to keep, so that it goes on by them when the choices change.
    pub fn names(&self, roles: &[RoleKey]) -> BTreeMap<RoleKey, String> {
        roles
            .iter()
            .filter_map(|role| Some((*role, self.get(*role)?.name.clone())))
            .collect()
    }

    /// The name the config or the board chose for the hub, whatever was named for this start.
    pub fn configured_hub(&self) -> Option<String> {
        match &self.hub_before_start {
            Some(before) => before.clone(),
            None => self.hub.as_ref().map(|choice| choice.name.clone()),
        }
    }

    pub fn is_empty(&self) -> bool {
        RoleKey::ALL.iter().all(|role| self.get(*role).is_none())
    }
}

/// The levels of one resolution. `registered` is whether the repository has an entry, without
/// which `reviewEngine` is not read.
pub(super) struct Levels<'a> {
    pub root: &'a Map<String, Value>,
    pub defaults: &'a Map<String, Value>,
    pub entry: &'a Map<String, Value>,
    pub registered: bool,
}

pub(super) fn resolve_roles(
    levels: &Levels<'_>,
    choices: &RoleChoices,
    warnings: &mut Vec<String>,
) -> Roles {
    for (place, level) in [
        ("", levels.root),
        ("defaults: ", levels.defaults),
        ("this repository: ", levels.entry),
    ] {
        // A value of the wrong shape is said once, at the level that holds it, whether or
        // not a more specific level leaves it out of use.
        let roles = match level.get("roles") {
            None | Some(Value::Null) => continue,
            Some(Value::Object(roles)) => roles,
            Some(other) => {
                warnings.push(not_an_object(place, other));
                continue;
            }
        };
        for (key, value) in roles {
            match RoleKey::ALL.iter().find(|role| role.as_str() == key) {
                Some(role) => {
                    if !matches!(value, Value::Null | Value::String(_)) {
                        warnings.push(not_a_name(place, *role, value));
                    }
                }
                None if key.starts_with("//") => {}
                None => warnings.push(format!(
                    "{place}roles.{key} is not a role (hub, worker, selfReview): ignored"
                )),
            }
        }
    }
    let choose = |role: RoleKey| match choices.chosen.get(&role) {
        Some(name) => Some(RoleChoice {
            name: name.clone(),
            source: RoleSource::Board,
            set_aside: Vec::new(),
            unusable: None,
        }),
        None => configured(levels, role),
    };
    Roles {
        hub: choose(RoleKey::Hub),
        worker: choose(RoleKey::Worker),
        self_review: choose(RoleKey::SelfReview),
        hub_before_start: None,
        older: RoleKey::ALL
            .iter()
            .filter_map(|role| Some((*role, older_says(levels, *role)?)))
            .collect(),
        unreadable: choices
            .unreadable
            .as_ref()
            .map(|why| format!("{} cannot be read ({why})", choices.path)),
    }
}

/// Said of a `roles` that is not an object. `place` is the level's prefix in a warning.
fn not_an_object(place: &str, value: &Value) -> String {
    format!(
        "{place}roles is {} but has to be an object",
        super::resolve::shape_of(value)
    )
}

/// Said of a role's value that is not a name.
fn not_a_name(place: &str, role: RoleKey, value: &Value) -> String {
    format!(
        "{place}roles.{} is {} but has to be the name of an agent",
        role.as_str(),
        super::resolve::shape_of(value)
    )
}

/// What the config says for `role`, without the board.
fn configured(levels: &Levels<'_>, role: RoleKey) -> Option<RoleChoice> {
    for (level, source) in most_specific_first(levels) {
        let unusable = |value: &Value, why: String| {
            Some(RoleChoice {
                name: value.to_string(),
                source,
                set_aside: Vec::new(),
                unusable: Some(why),
            })
        };
        match level.get("roles") {
            None => {}
            // As `null` is read elsewhere: unset here, and nothing from a level below.
            Some(Value::Null) => return None,
            Some(Value::Object(roles)) => match roles.get(role.as_str()) {
                None => {}
                Some(Value::Null) => return None,
                Some(Value::String(name)) if name.trim().is_empty() => {}
                Some(Value::String(name)) => {
                    return Some(RoleChoice {
                        name: name.trim().to_string(),
                        source,
                        set_aside: Vec::new(),
                        unusable: None,
                    });
                }
                Some(other) => return unusable(other, not_a_name(source.place(), role, other)),
            },
            Some(other) => return unusable(other, not_an_object(source.place(), other)),
        }
        if says_the_older_way(levels, level, source, role) {
            return None;
        }
    }
    None
}

/// The levels an entry of a repository is read over, the most specific first.
fn most_specific_first<'a>(levels: &Levels<'a>) -> [(&'a Map<String, Value>, RoleSource); 3] {
    [
        (levels.entry, RoleSource::Repository),
        (levels.defaults, RoleSource::Defaults),
        (levels.root, RoleSource::TopLevel),
    ]
}

/// The older key in effect for `role` and its level, whatever `roles` says.
fn older_says(levels: &Levels<'_>, role: RoleKey) -> Option<OlderKey> {
    most_specific_first(levels)
        .into_iter()
        .find(|(level, source)| says_the_older_way(levels, level, *source, role))
        .map(|(_, level)| OlderKey {
            key: role.legacy_keys()[0],
            level,
        })
}

/// Whether `level` is where the role's older key has its say: the command for a hub or a
/// worker that is in effect from this level, or a `reviewEngine` written here.
fn says_the_older_way(
    levels: &Levels<'_>,
    level: &Map<String, Value>,
    source: RoleSource,
    role: RoleKey,
) -> bool {
    let start = role.legacy_keys()[0];
    if role == RoleKey::SelfReview {
        // Read from the repository's merged entry and `defaults` only, `null` included.
        return levels.registered && source != RoleSource::TopLevel && level.contains_key(start);
    }
    // Only a command that is the one in effect: one a more specific level replaced or unset
    // says nothing.
    let in_effect = pick_level(levels.entry, levels.defaults, levels.root, start);
    level.get(start).is_some()
        && level.get(start) == in_effect.as_ref()
        && in_effect
            .as_ref()
            .and_then(Value::as_str)
            .is_some_and(|text| !text.trim().is_empty())
}

/// Name, under each choice, the older keys that are set and now not in effect.
pub(super) fn note_set_aside(roles: &mut Roles, levels: &Levels<'_>) {
    for role in RoleKey::ALL {
        let set_aside: Vec<OlderKey> = role
            .legacy_keys()
            .iter()
            .copied()
            .filter_map(|key| {
                let level = match role {
                    // Read from the repository's entry and `defaults` only.
                    RoleKey::SelfReview => most_specific_first(levels)
                        .into_iter()
                        .filter(|(_, source)| *source != RoleSource::TopLevel)
                        .find(|(level, _)| levels.registered && level.contains_key(key)),
                    _ => {
                        let in_effect = pick_level(levels.entry, levels.defaults, levels.root, key);
                        in_effect
                            .as_ref()
                            .and_then(Value::as_str)
                            .filter(|text| !text.is_empty())
                            .and_then(|_| {
                                most_specific_first(levels)
                                    .into_iter()
                                    .find(|(level, _)| level.get(key) == in_effect.as_ref())
                            })
                    }
                }?
                .1;
                Some(OlderKey { key, level })
            })
            .collect();
        if let Some(choice) = roles.get_mut(role) {
            choice.set_aside = set_aside;
        }
    }
}
